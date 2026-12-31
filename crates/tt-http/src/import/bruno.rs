//! A Bruno collection folder, as `.bru` files or OpenCollection `.yml`. The caller lists the
//! files of the chosen folder; a path written inside a file is never followed.

mod bru;
mod common;
mod yml;

use std::collections::BTreeMap;

use super::bundle::{self, Bundle, EnvironmentItem, Item};
use super::finish::finish;
use super::limits;
use super::{ImportError, MAX_INPUT, Seed, read};
use crate::model::{Auth, Row, Variable};

const MAX_FILES: usize = 20_000;
const MAX_TOTAL: usize = 256 * 1024 * 1024;
/// Components of a path; folders above the collection's limit are flattened later.
const MAX_PARTS: usize = 24;

/// One file of the chosen folder. `path` is relative to it, with `/`.
#[derive(Clone, Copy)]
pub struct SourceFile<'a> {
    pub path: &'a str,
    pub bytes: &'a [u8],
}

/// What a `folder` or `collection` file sets.
#[derive(Default)]
struct Level {
    name: String,
    seq: i64,
    auth: Auth,
    headers: Vec<Row>,
    variables: Vec<Variable>,
}

#[derive(Default)]
struct Directory {
    level: Level,
    /// `(seq, file name, request)`
    requests: Vec<(i64, String, Box<crate::model::Request>)>,
    folders: BTreeMap<String, Directory>,
}

impl Directory {
    fn at(&mut self, parts: &[&str]) -> &mut Directory {
        match parts.split_first() {
            Some((first, rest)) => self
                .folders
                .entry((*first).to_owned())
                .or_default()
                .at(rest),
            None => self,
        }
    }

    /// Folders first, then requests, each by `seq` and name. Depth is bounded by `MAX_PARTS`.
    fn items(mut self) -> Vec<Item> {
        let mut folders: Vec<(String, Directory)> = self.folders.into_iter().collect();
        folders.sort_by(|a, b| (a.1.level.seq, &a.0).cmp(&(b.1.level.seq, &b.0)));
        self.requests.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let mut items = Vec::new();
        for (dir, mut directory) in folders {
            let level = std::mem::take(&mut directory.level);
            let name = if level.name.is_empty() {
                dir
            } else {
                level.name
            };
            let inner = directory.items();
            let set = level.auth != Auth::Inherit
                || !level.headers.is_empty()
                || !level.variables.is_empty();
            // An empty folder that sets nothing has nothing to bring over.
            if inner.is_empty() && !set {
                continue;
            }
            let mut folder = bundle::folder(&name, inner);
            folder.folder.auth = level.auth;
            folder.folder.headers = level.headers;
            folder.folder.variables = level.variables;
            items.push(Item::Folder(Box::new(folder)));
        }
        items.extend(self.requests.into_iter().map(|r| Item::Request(r.2)));
        items
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn parts(path: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = path.split('/').collect();
    let plain = |p: &&str| !(p.is_empty() || p.starts_with('.') || p.contains(['\\', ':']));
    (parts.len() <= MAX_PARTS && parts.iter().all(plain) && !parts.contains(&"node_modules"))
        .then_some(parts)
}

pub fn import(files: &[SourceFile<'_>], name: &str, seed: Seed) -> Result<Bundle, ImportError> {
    let total: usize = files.iter().map(|f| f.bytes.len()).sum();
    if files.len() > MAX_FILES || total > MAX_TOTAL {
        return Err(ImportError::TooMany);
    }
    let is_yml = files.iter().any(|f| f.path == "opencollection.yml");
    let is_bru = files
        .iter()
        .any(|f| f.path == "bruno.json" || f.path == "collection.bru");
    if !is_yml && !is_bru {
        return Err(ImportError::NotThisFormat("a Bruno collection folder"));
    }
    let mut bundle = Bundle::new(name);
    let mut root = Directory::default();
    let mut sorted: Vec<&SourceFile<'_>> = files.iter().collect();
    sorted.sort_by_key(|f| f.path);
    for file in sorted {
        let Some(parts) = parts(file.path) else {
            continue;
        };
        let Some((&leaf, folders)) = parts.split_last() else {
            continue;
        };
        let extension = leaf.rsplit_once('.').map_or("", |(_, e)| e);
        let wanted = leaf == "bruno.json"
            || if is_yml {
                matches!(extension, "yml" | "yaml")
            } else {
                extension == "bru"
            };
        if !wanted {
            continue;
        }
        if file.bytes.len() > MAX_INPUT {
            bundle.report.add(file.path, "a file larger than 16 MB");
            continue;
        }
        let Ok(text) = read::text(file.bytes) else {
            bundle.report.add(file.path, "a file that is not text");
            continue;
        };
        let text = text.replace("\r\n", "\n");
        if leaf == "bruno.json" {
            if let Ok(value) = read::json(&text) {
                let title = limits::short(read::text_at(&value, "name"));
                if !title.is_empty() {
                    bundle.collection.name = title;
                }
            }
            continue;
        }
        let environment = folders == ["environments"];
        let place = Place {
            path: file.path,
            folders,
            leaf,
            environment,
        };
        let done = if is_yml {
            yml::file(&text, &place, &mut bundle, &mut root)
        } else {
            bru::file(&text, &place, &mut bundle, &mut root);
            Ok(())
        };
        if done.is_err() {
            bundle.report.add(file.path, "a file that can't be read");
        }
    }
    let level = std::mem::take(&mut root.level);
    if !level.name.is_empty() {
        bundle.collection.name = level.name;
    }
    bundle.collection.auth = level.auth;
    bundle.collection.headers = level.headers;
    bundle.collection.variables = level.variables;
    bundle.items = root.items();
    finish(bundle, seed)
}

struct Place<'a> {
    path: &'a str,
    folders: &'a [&'a str],
    leaf: &'a str,
    environment: bool,
}

fn add_environment(
    bundle: &mut Bundle,
    name: &str,
    variables: Vec<Variable>,
    secrets: Vec<super::Secret>,
) {
    bundle.environments.push(EnvironmentItem {
        environment: crate::model::Environment {
            format: crate::model::FORMAT,
            name: name.to_owned(),
            variables,
        },
        secrets,
    });
}
