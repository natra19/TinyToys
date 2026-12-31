//! Loading a whole collection. What someone else wrote is bounded in depth, count and bytes, and
//! links are not followed.

use std::fs;
use std::io;
use std::path::Path;

use super::conflicts::Stamp;
use super::files::{self, FileError, FileModel, disk};
use super::names::{RelPath, fold, is_plain_component};
use super::order::sort_by_order;
use super::trust;
use super::{MAX_DEPTH, MAX_REQUESTS};
use crate::model::{Collection, Environment, Folder, Request};

pub(crate) const COLLECTION_FILE: &str = "collection.toml";
pub(crate) const FOLDER_FILE: &str = "folder.toml";
pub(crate) const ENVIRONMENTS: &str = "environments";
/// Directory entries looked at, files of other programs included.
pub(crate) const MAX_ENTRIES: usize = 20_000;
/// Bytes of all files of one collection.
pub(crate) const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_ENVIRONMENTS: usize = 200;

/// A file as it was read. `newer`: show and send it, never change it.
#[derive(Clone, Debug)]
pub struct Loaded<M> {
    pub model: M,
    pub stamp: Stamp,
    pub newer: Option<u32>,
}

#[derive(Debug)]
pub struct RequestNode {
    pub path: RelPath,
    /// The title, or the file's name if it can't be read.
    pub name: String,
    pub file: Result<Loaded<Request>, FileError>,
}

#[derive(Debug)]
pub struct FolderNode {
    pub path: RelPath,
    pub name: String,
    /// `None`: there is no `folder.toml`.
    pub file: Option<Result<Loaded<Folder>, FileError>>,
    pub children: Vec<Node>,
}

#[derive(Debug)]
pub enum Node {
    Folder(Box<FolderNode>),
    Request(Box<RequestNode>),
}

impl Node {
    pub fn path(&self) -> &RelPath {
        match self {
            Self::Folder(folder) => &folder.path,
            Self::Request(request) => &request.path,
        }
    }
}

#[derive(Debug)]
pub struct EnvironmentNode {
    pub path: RelPath,
    pub name: String,
    pub file: Result<Loaded<Environment>, FileError>,
}

#[derive(Debug)]
pub struct Tree {
    pub file: Result<Loaded<Collection>, FileError>,
    pub name: String,
    pub children: Vec<Node>,
    pub environments: Vec<EnvironmentNode>,
    /// `Skipped N links that lead outside the collection.`
    pub links_outside: usize,
    /// Links that stay inside are not followed either: they could form a loop.
    pub links_inside: usize,
    /// Something was left out: too deep, too many or too large.
    pub truncated: bool,
}

/// The entry names of a folder, sorted so that limits cut at the same place every time.
pub(crate) fn entry_names(folder: &Path, limit: usize) -> io::Result<(Vec<String>, bool)> {
    let mut names = Vec::new();
    let mut entries = fs::read_dir(folder)?;
    for entry in entries.by_ref().take(limit) {
        if let Ok(name) = entry?.file_name().into_string() {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok((names, entries.next().is_some()))
}

pub(crate) fn is_toml(name: &str) -> bool {
    fold(name).ends_with(".toml")
}

/// Whether a file of this name in `folder` is a request.
pub(crate) fn is_request_name(folder: &RelPath, name: &str) -> bool {
    let name = fold(name);
    name.ends_with(".toml") && name != FOLDER_FILE && !(folder.is_root() && name == COLLECTION_FILE)
}

pub(crate) fn stem(name: &str) -> &str {
    if is_toml(name) {
        &name[..name.len() - ".toml".len()]
    } else {
        name
    }
}

pub(crate) fn read_model<M: FileModel>(
    path: &Path,
    fallback: &str,
) -> Result<Loaded<M>, FileError> {
    let bytes = disk::read(path).map_err(|error| match error.kind() {
        io::ErrorKind::FileTooLarge => FileError::TooLarge,
        _ => FileError::Unreadable,
    })?;
    let parsed = files::parse::<M>(&bytes, fallback)?;
    Ok(Loaded {
        model: parsed.model,
        stamp: Stamp::of(&bytes),
        newer: parsed.newer,
    })
}

struct Walk<'a> {
    root: &'a Path,
    entries: usize,
    requests: usize,
    bytes: u64,
    links_outside: usize,
    links_inside: usize,
    truncated: bool,
}

/// What a directory entry is, links not followed.
enum Kind {
    Folder,
    File(u64),
    Skip,
}

impl Walk<'_> {
    fn names(&mut self, rel: &RelPath) -> Vec<String> {
        let left = MAX_ENTRIES.saturating_sub(self.entries);
        let Ok((names, more)) = entry_names(&rel.under(self.root), left) else {
            self.truncated = true;
            return Vec::new();
        };
        self.entries += names.len();
        self.truncated |= more;
        names
    }

    fn kind(&mut self, path: &Path) -> Kind {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return Kind::Skip;
        };
        if meta.file_type().is_symlink() {
            // By the text of the target only: it must not be opened, it may be on a network.
            let inside = fs::read_link(path)
                .is_ok_and(|target| trust::link_stays_inside(self.root, path, &target));
            if inside {
                self.links_inside += 1;
            } else {
                self.links_outside += 1;
            }
            Kind::Skip
        } else if meta.is_dir() {
            Kind::Folder
        } else {
            Kind::File(meta.len())
        }
    }

    fn within_budget(&mut self, length: u64) -> bool {
        let fits = self.bytes + length.min(super::MAX_FILE) <= MAX_TOTAL;
        if fits {
            self.bytes += length.min(super::MAX_FILE);
        } else {
            self.truncated = true;
        }
        fits
    }

    fn folder(&mut self, rel: &RelPath, order: &[String]) -> Vec<Node> {
        let mut nodes = Vec::new();
        for name in self.names(rel) {
            if name.starts_with('.') || !is_plain_component(&name) {
                continue;
            }
            // Read by `environments`.
            if rel.is_root() && fold(&name) == ENVIRONMENTS {
                continue;
            }
            let Some(path) = rel.join(&name) else {
                continue;
            };
            match self.kind(&path.under(self.root)) {
                Kind::Folder => {
                    nodes.extend(self.subfolder(path).map(|f| Node::Folder(Box::new(f))));
                }
                Kind::File(length) if is_request_name(rel, &name) => {
                    if self.requests >= MAX_REQUESTS {
                        self.truncated = true;
                    } else if self.within_budget(length) {
                        self.requests += 1;
                        nodes.push(Node::Request(Box::new(self.request(path))));
                    }
                }
                Kind::File(_) | Kind::Skip => {}
            }
        }
        sort_by_order(&mut nodes, order, |node| node.path().name());
        nodes
    }

    fn subfolder(&mut self, path: RelPath) -> Option<FolderNode> {
        let folder = path.under(self.root);
        // Another collection is opened on its own.
        if fs::symlink_metadata(folder.join(COLLECTION_FILE)).is_ok() {
            return None;
        }
        if path.depth() > MAX_DEPTH {
            self.truncated = true;
            return None;
        }
        let meta = folder.join(FOLDER_FILE);
        let file = fs::symlink_metadata(&meta).ok().and_then(|found| {
            self.within_budget(found.len())
                .then(|| read_model::<Folder>(&meta, path.name()))
        });
        let (name, order) = match &file {
            Some(Ok(loaded)) => (loaded.model.name.clone(), loaded.model.order.clone()),
            _ => (path.name().to_owned(), Vec::new()),
        };
        let children = self.folder(&path, &order);
        Some(FolderNode {
            path,
            name,
            file,
            children,
        })
    }

    fn request(&self, path: RelPath) -> RequestNode {
        let fallback = stem(path.name()).to_owned();
        let file = read_model::<Request>(&path.under(self.root), &fallback);
        let name = file
            .as_ref()
            .map_or(fallback, |loaded| loaded.model.name.clone());
        RequestNode { path, name, file }
    }

    fn environments(&mut self) -> Vec<EnvironmentNode> {
        let Some(folder) = RelPath::root().join(ENVIRONMENTS) else {
            return Vec::new();
        };
        if !matches!(self.kind(&folder.under(self.root)), Kind::Folder) {
            return Vec::new();
        }
        let mut found = Vec::new();
        for name in self.names(&folder) {
            let Some(path) = folder.join(&name) else {
                continue;
            };
            if name.starts_with('.') || !is_toml(&name) {
                continue;
            }
            let Kind::File(length) = self.kind(&path.under(self.root)) else {
                continue;
            };
            if found.len() >= MAX_ENVIRONMENTS {
                self.truncated = true;
                break;
            }
            if !self.within_budget(length) {
                continue;
            }
            let file = read_model::<Environment>(&path.under(self.root), stem(&name));
            let title = file.as_ref().map_or_else(
                |_| stem(&name).to_owned(),
                |loaded| loaded.model.name.clone(),
            );
            found.push(EnvironmentNode {
                path,
                name: title,
                file,
            });
        }
        found.sort_by_cached_key(|environment| fold(&environment.name));
        found
    }
}

/// `root` is canonical and holds a plain `collection.toml`.
pub(crate) fn tree(root: &Path) -> Tree {
    let mut walk = Walk {
        root,
        entries: 0,
        requests: 0,
        bytes: 0,
        links_outside: 0,
        links_inside: 0,
        truncated: false,
    };
    let folder_name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = root.join(COLLECTION_FILE);
    // A link as `collection.toml` is counted and reported as unreadable.
    let _ = walk.kind(&meta);
    let file = read_model::<Collection>(&meta, &folder_name);
    let (name, order) = match &file {
        Ok(loaded) => (loaded.model.name.clone(), loaded.model.order.clone()),
        Err(_) => (folder_name, Vec::new()),
    };
    let children = walk.folder(&RelPath::root(), &order);
    let environments = walk.environments();
    Tree {
        file,
        name,
        children,
        environments,
        links_outside: walk.links_outside,
        links_inside: walk.links_inside,
        truncated: walk.truncated,
    }
}
