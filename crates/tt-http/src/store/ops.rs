//! A collection folder on disk: open, save and create. Renaming, moving, duplicating and
//! deleting are in `ops/change.rs`.

mod change;
mod order_edit;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::conflicts::{self, DiskState, Expected, Stamp};
use super::files::{self, FileError, FileModel, disk};
use super::load::{self, COLLECTION_FILE, ENVIRONMENTS, FOLDER_FILE, Loaded, Tree};
use super::local::PathData;
use super::names::{RelPath, fold, free_name, slug};
use super::{MAX_DEPTH, MAX_REQUESTS, MoveNew, StoreError};
use crate::model::{Auth, Collection, Environment, FORMAT, Folder, Request};

pub use change::{Deleted, Moved};

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("This folder is not there.")]
    Missing,
    #[error("there is no collection.toml in this folder")]
    NotACollection,
    #[error("the folder can't be read")]
    Unreadable,
}

/// A new file or folder. `order_saved` is false if the parent's `order` could not be written;
/// the item is there all the same and follows by name.
#[derive(Clone, Debug)]
pub struct Created {
    pub path: RelPath,
    pub stamp: Stamp,
    pub order_saved: bool,
}

/// An open collection folder. Opening the same folder twice gives an equal value.
#[derive(Clone)]
pub struct CollectionDir {
    /// Canonical, so a `\\?\` path: long names work and names are taken literally.
    root: PathBuf,
    move_new: MoveNew,
}

impl PartialEq for CollectionDir {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
    }
}

impl Eq for CollectionDir {}

impl CollectionDir {
    pub fn open(folder: &Path, move_new: MoveNew) -> Result<Self, OpenError> {
        let root = fs::canonicalize(folder).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => OpenError::Missing,
            _ => OpenError::Unreadable,
        })?;
        match fs::symlink_metadata(root.join(COLLECTION_FILE)) {
            Ok(_) => Ok(Self { root, move_new }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(OpenError::NotACollection),
            Err(_) => Err(OpenError::Unreadable),
        }
    }

    /// Makes `<parent>/<name>/collection.toml` in a new folder. `random` becomes the id.
    pub fn create(
        parent: &Path,
        name: &str,
        random: [u8; 16],
        move_new: MoveNew,
    ) -> Result<Self, StoreError> {
        fs::create_dir_all(parent)?;
        let parent = fs::canonicalize(parent)?;
        let stem = slug(name, "collection");
        let folder = free_name(&stem, "", |name| {
            fs::symlink_metadata(parent.join(name)).is_ok()
        })
        .ok_or(StoreError::Exists)?;
        let bytes = files::render_new(&Collection {
            format: FORMAT,
            id: uuid_v4(random),
            name: name.to_owned(),
            order: Vec::new(),
            auth: Auth::Inherit,
            headers: Vec::new(),
            variables: Vec::new(),
        })?;
        let root = parent.join(folder);
        fs::create_dir(&root)?;
        let written = disk::write(&root.join(COLLECTION_FILE), &bytes, disk::Existing::Keep);
        if let Err(error) = written {
            // Empty and made just now.
            let _ = fs::remove_dir(&root);
            return Err(error.into());
        }
        Ok(Self { root, move_new })
    }

    /// The canonical folder, part of the key of secrets and trust.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn load(&self) -> Tree {
        load::tree(&self.root)
    }

    /// The path of `rel`, refused if a link stands anywhere on it.
    pub(crate) fn resolve(&self, rel: &RelPath) -> Result<PathBuf, StoreError> {
        let mut path = self.root.clone();
        for part in rel.parts() {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_symlink() => return Err(StoreError::Outside),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(path)
    }

    /// The name a file without `name` goes by.
    fn fallback(&self, rel: &RelPath) -> String {
        match rel.name() {
            FOLDER_FILE => rel.parent().name().to_owned(),
            COLLECTION_FILE if rel.depth() == 1 => self
                .root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            name => load::stem(name).to_owned(),
        }
    }

    fn read_bytes(&self, rel: &RelPath) -> Result<(PathBuf, Vec<u8>), StoreError> {
        let path = self.resolve(rel)?;
        let bytes = disk::read(&path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => StoreError::Removed,
            io::ErrorKind::FileTooLarge => FileError::TooLarge.into(),
            io::ErrorKind::InvalidInput => FileError::Unreadable.into(),
            kind => StoreError::Io(kind),
        })?;
        Ok((path, bytes))
    }

    pub fn read<M: FileModel>(&self, rel: &RelPath) -> Result<Loaded<M>, StoreError> {
        let (_, bytes) = self.read_bytes(rel)?;
        let parsed = files::parse::<M>(&bytes, &self.fallback(rel))?;
        Ok(Loaded {
            model: parsed.model,
            stamp: Stamp::of(&bytes),
            newer: parsed.newer,
        })
    }

    /// For the check when the window gets focus.
    pub fn state(&self, rel: &RelPath, stamp: Stamp) -> DiskState {
        match self.resolve(rel) {
            Ok(path) => conflicts::state_of(&path, stamp),
            Err(_) => DiskState::Unreadable,
        }
    }

    /// Writes `model` into the file at `rel`. An unchanged model writes nothing.
    pub fn save<M: FileModel>(
        &self,
        rel: &RelPath,
        model: &M,
        expected: Expected,
    ) -> Result<Stamp, StoreError> {
        let (path, old) = self.read_bytes(rel)?;
        let current = Stamp::of(&old);
        if matches!(expected, Expected::Unchanged(stamp) if stamp != current) {
            return Err(StoreError::Changed { current });
        }
        let Some(new) = files::render_update(&old, model, &self.fallback(rel))? else {
            return Ok(current);
        };
        disk::write(&path, &new, disk::Existing::Replace)?;
        Ok(Stamp::of(&new))
    }

    /// `Save again`: writes the removed file of an open tab anew, never over another one. It is
    /// the same item, so what is kept under the path stays.
    pub fn save_again<M: FileModel>(&self, rel: &RelPath, model: &M) -> Result<Stamp, StoreError> {
        if rel.is_root() || rel.depth() > MAX_DEPTH + 1 {
            return Err(StoreError::NotAllowed);
        }
        let bytes = files::render_new(model)?;
        let path = self.resolve(rel)?;
        fs::create_dir_all(self.resolve(&rel.parent())?)?;
        disk::write(&path, &bytes, disk::Existing::Keep)?;
        Ok(Stamp::of(&bytes))
    }

    /// The names in `folder`, folded.
    pub(crate) fn taken(&self, folder: &RelPath) -> Result<Vec<String>, StoreError> {
        let (names, more) = load::entry_names(&self.resolve(folder)?, load::MAX_ENTRIES)?;
        if more {
            return Err(StoreError::TooLarge);
        }
        Ok(names.iter().map(|name| fold(name)).collect())
    }

    pub(crate) fn free_child(
        &self,
        folder: &RelPath,
        stem: &str,
        extension: &str,
    ) -> Result<RelPath, StoreError> {
        let taken = self.taken(folder)?;
        free_name(stem, extension, |name| taken.contains(&fold(name)))
            .and_then(|name| folder.join(&name))
            .ok_or(StoreError::Exists)
    }

    fn write_new(&self, rel: &RelPath, bytes: &[u8]) -> Result<Stamp, StoreError> {
        disk::write(&self.resolve(rel)?, bytes, disk::Existing::Keep)?;
        Ok(Stamp::of(bytes))
    }

    fn check_folder(&self, folder: &RelPath) -> Result<(), StoreError> {
        let meta = fs::symlink_metadata(self.resolve(folder)?)?;
        let environments = folder
            .parts()
            .first()
            .is_some_and(|p| fold(p) == ENVIRONMENTS);
        if meta.is_dir() && !environments {
            Ok(())
        } else {
            Err(StoreError::NotAllowed)
        }
    }

    pub fn create_request(
        &self,
        folder: &RelPath,
        request: &Request,
        data: &mut dyn PathData,
    ) -> Result<Created, StoreError> {
        self.check_folder(folder)?;
        if self.count_requests() >= MAX_REQUESTS {
            return Err(StoreError::TooLarge);
        }
        let bytes = files::render_new(request)?;
        let path = self.free_child(folder, &slug(&request.name, "request"), ".toml")?;
        data.claim(&path)?;
        let stamp = self.write_new(&path, &bytes)?;
        let order_saved = self.append_to_order(folder, path.name()).is_ok();
        Ok(Created {
            path,
            stamp,
            order_saved,
        })
    }

    pub fn create_folder(
        &self,
        parent: &RelPath,
        meta: &Folder,
        data: &mut dyn PathData,
    ) -> Result<Created, StoreError> {
        self.check_folder(parent)?;
        if parent.depth() >= MAX_DEPTH {
            return Err(StoreError::TooDeep);
        }
        let bytes = files::render_new(meta)?;
        let path = self.free_child(parent, &slug(&meta.name, "folder"), "")?;
        let folder = self.resolve(&path)?;
        data.claim(&path)?;
        fs::create_dir(&folder)?;
        let written = disk::write(&folder.join(FOLDER_FILE), &bytes, disk::Existing::Keep);
        if let Err(error) = written {
            let _ = fs::remove_dir(&folder);
            return Err(error.into());
        }
        let order_saved = self.append_to_order(parent, path.name()).is_ok();
        Ok(Created {
            path,
            stamp: Stamp::of(&bytes),
            order_saved,
        })
    }

    pub fn create_environment(
        &self,
        environment: &Environment,
        data: &mut dyn PathData,
    ) -> Result<Created, StoreError> {
        let folder = RelPath::parse(ENVIRONMENTS).ok_or(StoreError::NotAllowed)?;
        let bytes = files::render_new(environment)?;
        match fs::create_dir(self.resolve(&folder)?) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let path = self.free_child(&folder, &slug(&environment.name, "environment"), ".toml")?;
        data.claim(&path)?;
        let stamp = self.write_new(&path, &bytes)?;
        Ok(Created {
            path,
            stamp,
            order_saved: true,
        })
    }

    /// Requests in the folders, links and other collections left out.
    pub(crate) fn count_requests(&self) -> usize {
        let mut pending = vec![RelPath::root()];
        let (mut seen, mut requests) = (0, 0);
        while let Some(folder) = pending.pop() {
            let path = folder.under(&self.root);
            let left = load::MAX_ENTRIES.saturating_sub(seen);
            let Ok((names, _)) = load::entry_names(&path, left) else {
                continue;
            };
            seen += names.len();
            for name in names {
                let Some(child) = folder.join(&name).filter(|_| !name.starts_with('.')) else {
                    continue;
                };
                let Ok(meta) = fs::symlink_metadata(child.under(&self.root)) else {
                    continue;
                };
                let skipped = folder.is_root() && fold(&name) == ENVIRONMENTS;
                if meta.is_dir() && !skipped && child.depth() <= MAX_DEPTH {
                    pending.push(child);
                } else if meta.is_file() && load::is_request_name(&folder, &name) {
                    requests += 1;
                }
            }
        }
        requests
    }
}

/// The folder is private to the user.
impl std::fmt::Debug for CollectionDir {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CollectionDir(..)")
    }
}

fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-")
}
