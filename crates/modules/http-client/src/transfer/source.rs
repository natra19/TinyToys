//! The chosen file or folder: what it looks like, and reading it. Links are not followed and
//! nothing outside the choice is opened.

use std::fs::{self, File};
use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use tt_http::import::bruno::SourceFile;
use tt_http::import::{self, Bundle, ImportError, MAX_INPUT, Seed};
use tt_win::file_dialog::Filter;

use super::Stop;

/// Limits of a Bruno folder, as the importer checks them again.
const MAX_FILES: usize = 20_000;
const MAX_TOTAL: usize = 256 * 1024 * 1024;
/// Entries looked at, files of other programs included.
const MAX_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 24;

/// What can be imported, in the order of the segments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Curl,
    Postman,
    Http,
    Bruno,
    OpenApi,
    Har,
}

const KINDS: [Kind; 6] = [
    Kind::Curl,
    Kind::Postman,
    Kind::Http,
    Kind::Bruno,
    Kind::OpenApi,
    Kind::Har,
];

impl Kind {
    pub(crate) fn at(index: usize) -> Self {
        KINDS.get(index).copied().unwrap_or_default()
    }

    pub(crate) fn index(self) -> usize {
        KINDS.iter().position(|kind| *kind == self).unwrap_or(0)
    }

    pub(crate) fn is_folder(self) -> bool {
        self == Self::Bruno
    }

    /// The first filter is the one the Windows picker starts with.
    pub(crate) fn filters(self) -> Vec<Filter> {
        let (name, pattern) = match self {
            Self::Curl | Self::Bruno => return Vec::new(),
            Self::Postman => ("Postman JSON", "*.json"),
            Self::Http => (".http files", "*.http;*.rest;*.env.json"),
            Self::OpenApi => ("OpenAPI", "*.json;*.yaml;*.yml"),
            Self::Har => ("HAR", "*.har;*.json"),
        };
        [(name, pattern), ("All files", "*.*")]
            .map(|(name, pattern)| Filter {
                name: name.to_owned(),
                pattern: pattern.to_owned(),
            })
            .into()
    }

    /// The line under the two fields.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Self::Curl => "Opens as a new unsaved tab. Nothing is sent.",
            Self::Postman => {
                "A collection or environment file (v2.1). Files are read on this PC; nothing is \
                 downloaded."
            }
            Self::Http => {
                "A .http or .rest file, or http-client.env.json. Files are read on this PC; \
                 nothing is downloaded."
            }
            Self::Bruno => {
                "The folder of a Bruno collection. Files are read on this PC; nothing is \
                 downloaded."
            }
            Self::OpenApi => {
                "OpenAPI 3, JSON or YAML. Files are read on this PC; nothing is downloaded."
            }
            Self::Har => {
                "A HAR file saved by a browser. Files are read on this PC; nothing is downloaded."
            }
        }
    }
}

/// What a chosen file is, as far as that is certain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Detected {
    pub(crate) kind: Option<Kind>,
    /// It holds environments and no request, so it may go into an open collection.
    pub(crate) environments_only: bool,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The bytes of a plain file. A link is refused.
fn read_file(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if meta.len() > limit as u64 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

fn unreadable(error: &io::Error) -> Stop {
    match error.kind() {
        io::ErrorKind::FileTooLarge => Stop::Failed(ImportError::TooLarge.to_string()),
        io::ErrorKind::InvalidInput => Stop::because("this is a link or not a file"),
        io::ErrorKind::NotFound => Stop::because("the file is not there"),
        _ => Stop::because("the file can't be read"),
    }
}

fn detect_json(value: &Value) -> Detected {
    let is = |kind| Detected {
        kind: Some(kind),
        environments_only: false,
    };
    let schema = value["info"]["schema"].as_str().unwrap_or_default();
    if schema.contains("getpostman.com") || value["info"]["_postman_id"].is_string() {
        is(Kind::Postman)
    } else if value["openapi"].is_string() || value["swagger"].is_string() {
        is(Kind::OpenApi)
    } else if value["log"]["entries"].is_array() {
        is(Kind::Har)
    } else if value["values"].is_array() && value["_postman_variable_scope"].is_string() {
        Detected {
            kind: Some(Kind::Postman),
            environments_only: true,
        }
    } else {
        Detected::default()
    }
}

/// By the name, then by what a JSON or YAML file says it is. A file that can't be read is left
/// for the import to say so.
pub(crate) fn detect(path: &Path) -> Detected {
    let name = name_of(path).to_lowercase();
    let is = |kind, environments_only| Detected {
        kind: Some(kind),
        environments_only,
    };
    let extension = name.rsplit_once('.').map_or("", |(_, end)| end);
    if name == "http-client.env.json" || name == "http-client.private.env.json" {
        return is(Kind::Http, true);
    }
    match extension {
        "http" | "rest" => return is(Kind::Http, false),
        "har" => return is(Kind::Har, false),
        "json" | "yaml" | "yml" => {}
        _ => return Detected::default(),
    }
    let Ok(bytes) = read_file(path, MAX_INPUT) else {
        return Detected::default();
    };
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    if extension == "json" {
        // nesting is limited by the reader itself
        return serde_json::from_slice(bytes)
            .map_or_else(|_| Detected::default(), |v| detect_json(&v));
    }
    if bytes
        .split(|&b| b == b'\n')
        .any(|line| line.starts_with(b"openapi:") || line.starts_with(b"swagger:"))
    {
        is(Kind::OpenApi, false)
    } else {
        Detected::default()
    }
}

fn check(cancel: &AtomicBool) -> Result<(), Stop> {
    if cancel.load(Ordering::SeqCst) {
        Err(Stop::Cancelled)
    } else {
        Ok(())
    }
}

/// The files of a Bruno folder, by their path below it with `/`.
struct Listing {
    files: Vec<(String, Vec<u8>)>,
    links: usize,
}

fn wanted(name: &str) -> bool {
    let name = name.to_lowercase();
    name == "bruno.json"
        || [".bru", ".yml", ".yaml"]
            .iter()
            .any(|end| name.ends_with(end))
}

fn list(root: &Path, cancel: &AtomicBool) -> Result<Listing, Stop> {
    let meta = fs::symlink_metadata(root).map_err(|e| unreadable(&e))?;
    if !meta.is_dir() {
        return Err(Stop::because("this is a link or not a folder"));
    }
    let too_many = || Stop::Failed(ImportError::TooMany.to_string());
    let mut listing = Listing {
        files: Vec::new(),
        links: 0,
    };
    let mut pending: Vec<(PathBuf, String, usize)> = vec![(root.to_owned(), String::new(), 0)];
    let (mut seen, mut total) = (0, 0);
    while let Some((folder, prefix, depth)) = pending.pop() {
        check(cancel)?;
        let entries = fs::read_dir(&folder).map_err(|_| Stop::because("a folder can't be read"))?;
        for entry in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return Err(too_many());
            }
            let entry = entry.map_err(|_| Stop::because("a folder can't be read"))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            // of the entry itself: a link or junction says so and is not opened
            let kind = entry.file_type().map_err(|e| unreadable(&e))?;
            if kind.is_symlink() {
                listing.links += 1;
            } else if kind.is_dir() {
                if depth < MAX_DEPTH {
                    pending.push((entry.path(), format!("{prefix}{name}/"), depth + 1));
                }
            } else if kind.is_file() && wanted(&name) {
                check(cancel)?;
                if listing.files.len() >= MAX_FILES {
                    return Err(too_many());
                }
                let bytes = read_file(&entry.path(), MAX_INPUT).map_err(|e| unreadable(&e))?;
                total += bytes.len();
                if total > MAX_TOTAL {
                    return Err(too_many());
                }
                listing.files.push((format!("{prefix}{name}"), bytes));
            }
        }
    }
    listing.files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(listing)
}

fn parsed(kind: Kind, path: &Path, seed: Seed, cancel: &AtomicBool) -> Result<Bundle, Stop> {
    let failed = |error: ImportError| Stop::Failed(error.to_string());
    if kind.is_folder() {
        let listing = list(path, cancel)?;
        let files: Vec<SourceFile<'_>> = listing
            .files
            .iter()
            .map(|(path, bytes)| SourceFile { path, bytes })
            .collect();
        let mut bundle = import::bruno::import(&files, &name_of(path), seed).map_err(failed)?;
        if listing.links > 0 {
            bundle.report.left_out.push(import::LeftOut {
                at: String::new(),
                what: format!("links that were not followed: {}", listing.links),
            });
        }
        return Ok(bundle);
    }
    let bytes = read_file(path, MAX_INPUT).map_err(|e| unreadable(&e))?;
    check(cancel)?;
    let file = name_of(path);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = file.to_lowercase();
    match kind {
        Kind::Postman => import::postman::import(&bytes, seed),
        Kind::Http if lower.ends_with(".env.json") => {
            import::http_file::environments(&bytes, lower.ends_with(".private.env.json"), seed)
        }
        Kind::Http => import::http_file::import(&bytes, &stem, seed),
        Kind::OpenApi => import::openapi::import(&bytes, seed),
        Kind::Har => import::har::import(&bytes, &stem, seed),
        Kind::Curl | Kind::Bruno => Err(ImportError::Empty),
    }
    .map_err(failed)
}

/// Reads and parses the source. A panic over a hostile file ends as a failure.
pub(crate) fn read(
    kind: Kind,
    path: &Path,
    seed: Seed,
    cancel: &AtomicBool,
) -> Result<Bundle, Stop> {
    check(cancel)?;
    let bundle = catch_unwind(AssertUnwindSafe(|| parsed(kind, path, seed, cancel)))
        .unwrap_or_else(|_| Err(Stop::because("the file could not be read")))?;
    check(cancel)?;
    Ok(bundle)
}
