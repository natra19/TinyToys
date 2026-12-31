//! Trust keys: which collection may use which secrets, hosts and files.
//!
//! Secrets and trust entries are keyed by the collection's id **and** its folder, so a copy of
//! someone's collection, or one that claims another's id, cannot reach them.

use std::fmt;
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

/// Which collection trust belongs to.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionKey {
    id: String,
    root: String,
}

impl CollectionKey {
    /// `root` is [`crate::store::CollectionDir::root`]. `None` for a collection without an id:
    /// it gets no secrets and no trust.
    pub fn new(id: &str, root: &Path) -> Option<Self> {
        let root = simplified(root).to_string_lossy().into_owned();
        (!id.is_empty() && !root.is_empty()).then(|| Self {
            id: id.to_owned(),
            root,
        })
    }

    /// The bucket of `All collections`.
    pub fn globals() -> Self {
        Self {
            id: String::new(),
            root: String::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub(crate) fn at(&self, root: &str) -> Self {
        Self {
            id: self.id.clone(),
            root: root.to_owned(),
        }
    }
}

impl fmt::Debug for CollectionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CollectionKey(..)")
    }
}

/// Where a file path written in a request leads, judged by its text alone: nothing is touched.
/// The test of trust is made again on the file that is finally opened.
#[derive(Clone, PartialEq, Eq)]
pub enum Reference {
    Inside(PathBuf),
    Outside(PathBuf),
    /// Never opened or checked for existence: `Choose the file yourself.`
    Network,
    /// A device, a stream or a name Windows would read as another.
    Invalid,
}

impl fmt::Debug for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Inside(_) => "Inside(..)",
            Self::Outside(_) => "Outside(..)",
            Self::Network => "Network",
            Self::Invalid => "Invalid",
        })
    }
}

/// `\\?\C:\x` as `C:\x` and `\\?\UNC\s\x` as `\\s\x`.
pub(crate) fn simplified(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

fn is_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || numbered("COM")
        || numbered("LPT")
}

/// `.` and `..` taken out, as Windows does before it opens a path.
fn normalised(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => {
                let name = name.to_str()?;
                if name.ends_with(['.', ' ']) || name.contains(':') || is_device(name) {
                    return None;
                }
                out.push(name);
            }
        }
    }
    Some(out)
}

fn parts(path: &Path, fold: bool) -> Vec<String> {
    simplified(path)
        .components()
        .map(|component| {
            let text = component.as_os_str().to_string_lossy();
            if fold {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

fn below(root: &Path, path: &Path, fold: bool) -> bool {
    let (root, path) = (parts(root, fold), parts(path, fold));
    path.len() > root.len() && path[..root.len()] == root[..]
}

/// Whether the opened file lies in the collection. Both are final paths and carry the case of
/// the disk, so they are compared exactly: a folder may hold names differing in case only.
pub fn is_inside(root: &Path, path: &Path) -> bool {
    below(root, path, false)
}

/// For typed text, which need not have the case of the disk: a first judgement only.
fn below_folded(root: &Path, path: &Path) -> bool {
    below(root, path, true)
}

/// `text` is a path from a file of the collection at `root`, relative to it or absolute.
pub fn classify_reference(root: &Path, text: &str) -> Reference {
    let text = text.replace('/', "\\");
    if text.starts_with(r"\\") {
        return Reference::Network;
    }
    if text.is_empty() || text.contains('\0') {
        return Reference::Invalid;
    }
    let root = simplified(root);
    let path = Path::new(&text);
    let joined = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            // `C:x` is relative to a folder nobody chose.
            if !matches!(prefix.kind(), Prefix::Disk(_)) || !path.has_root() {
                return Reference::Invalid;
            }
            path.to_path_buf()
        }
        // `\x` is on the drive of the collection.
        _ => root.join(path),
    };
    match normalised(&joined) {
        None => Reference::Invalid,
        Some(path) if simplified(&path).to_string_lossy().starts_with(r"\\") => {
            if below_folded(&root, &path) {
                Reference::Inside(path)
            } else {
                Reference::Network
            }
        }
        Some(path) if below_folded(&root, &path) => Reference::Inside(path),
        Some(path) => Reference::Outside(path),
    }
}

/// Whether the target of the link at `link` stays in the collection, by its text alone.
pub(crate) fn link_stays_inside(root: &Path, link: &Path, target: &Path) -> bool {
    let target = simplified(target);
    let joined = match link.parent() {
        Some(parent) if target.is_relative() => simplified(parent).join(target),
        _ => target,
    };
    // With a child appended, so that the collection folder itself counts: a loop, not a way out.
    normalised(&joined).is_some_and(|path| below_folded(root, &path.join("child")))
}
