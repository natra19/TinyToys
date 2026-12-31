//! Rename, move, duplicate and delete.

use std::fs;
use std::io;
use std::path::Path;

use super::{CollectionDir, Created};
use crate::model::{Auth, Collection, Environment, FORMAT, Folder, Request};
use crate::store::conflicts::Stamp;
use crate::store::files::{self, FileError, FileModel, disk};
use crate::store::load::{self, ENVIRONMENTS, FOLDER_FILE};
use crate::store::local::PathData;
use crate::store::names::{RelPath, fold, free_name, slug};
use crate::store::{MAX_DEPTH, MAX_REQUESTS, RecycleBin, Recycled, StoreError};

/// The new place of a renamed or moved item. `local_saved` is false if its secrets and local
/// settings moved in memory only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: RelPath,
    pub to: RelPath,
    pub order_saved: bool,
    pub local_saved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    Done {
        order_saved: bool,
    },
    /// `This drive has no Recycle Bin. Delete permanently?` Nothing was touched.
    NoRecycleBin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Request,
    Folder,
    Environment,
}

impl CollectionDir {
    /// What may be renamed, moved or deleted: never the collection, its own files or a link.
    fn item(&self, rel: &RelPath) -> Result<Item, StoreError> {
        if rel.is_root() {
            return Err(StoreError::NotAllowed);
        }
        let meta = fs::symlink_metadata(self.resolve(rel)?)?;
        let in_environments = fold(&rel.parts()[0]) == ENVIRONMENTS;
        if in_environments {
            return if rel.depth() == 2 && meta.is_file() && load::is_toml(rel.name()) {
                Ok(Item::Environment)
            } else {
                Err(StoreError::NotAllowed)
            };
        }
        if meta.is_dir() {
            Ok(Item::Folder)
        } else if meta.is_file() && load::is_request_name(&rel.parent(), rel.name()) {
            Ok(Item::Request)
        } else {
            Err(StoreError::NotAllowed)
        }
    }

    /// A newer file is never renamed, moved or deleted, also not with its folder.
    fn refuse_newer(&self, rel: &RelPath) -> Result<(), StoreError> {
        let mut pending = vec![self.resolve(rel)?];
        let mut seen = 0;
        while let Some(path) = pending.pop() {
            seen += 1;
            if seen > load::MAX_ENTRIES {
                return Err(StoreError::TooLarge);
            }
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                for entry in fs::read_dir(&path)?.take(load::MAX_ENTRIES) {
                    pending.push(entry?.path());
                }
            } else if meta.is_file() && load::is_toml(&path.to_string_lossy()) {
                refuse_newer_file(&path)?;
            }
        }
        Ok(())
    }

    /// Renames the file or folder after `title` and sets `name` in it. For the collection
    /// itself (`rel` is the root) only the name changes.
    pub fn rename(
        &self,
        rel: &RelPath,
        title: &str,
        data: &mut dyn PathData,
    ) -> Result<Moved, StoreError> {
        if rel.is_root() {
            return self.rename_collection(title);
        }
        let item = self.item(rel)?;
        self.refuse_newer(rel)?;
        let meta = match item {
            Item::Folder => rel.join(FOLDER_FILE).ok_or(StoreError::NotAllowed)?,
            Item::Request | Item::Environment => rel.clone(),
        };
        let to = self.renamed_path(rel, item, title)?;
        if to != *rel {
            data.claim(&to)?;
        }
        let before = match item {
            Item::Folder => self.set_title::<Folder>(&meta, title)?,
            Item::Request => self.set_title::<Request>(&meta, title)?,
            Item::Environment => self.set_title::<Environment>(&meta, title)?,
        };
        if to != *rel {
            let renamed = disk::rename_new(self.move_new, &self.resolve(rel)?, &self.resolve(&to)?);
            if let Err(error) = renamed {
                self.restore(&meta, before)?;
                return Err(error.into());
            }
        }
        let order_saved = item == Item::Environment
            || to == *rel
            || self
                .rename_in_order(&rel.parent(), rel.name(), Some(to.name()))
                .is_ok();
        let local_saved = to == *rel || data.moved(rel, &to).is_ok();
        Ok(Moved {
            from: rel.clone(),
            to,
            order_saved,
            local_saved,
        })
    }

    fn rename_collection(&self, title: &str) -> Result<Moved, StoreError> {
        let meta = RelPath::parse(load::COLLECTION_FILE).ok_or(StoreError::NotAllowed)?;
        self.set_title::<Collection>(&meta, title)?;
        Ok(Moved {
            from: RelPath::root(),
            to: RelPath::root(),
            order_saved: true,
            local_saved: true,
        })
    }

    fn renamed_path(&self, rel: &RelPath, item: Item, title: &str) -> Result<RelPath, StoreError> {
        let (fallback, extension) = match item {
            Item::Request => ("request", ".toml"),
            Item::Folder => ("folder", ""),
            Item::Environment => ("environment", ".toml"),
        };
        // Only the entry spelled exactly like this one is the item itself.
        let (names, _) = load::entry_names(&self.resolve(&rel.parent())?, load::MAX_ENTRIES)?;
        let taken: Vec<String> = names
            .iter()
            .filter(|name| *name != rel.name())
            .map(|name| fold(name))
            .collect();
        let stem = slug(title, fallback);
        free_name(&stem, extension, |name| taken.contains(&fold(name)))
            .and_then(|name| rel.parent().join(&name))
            .ok_or(StoreError::Exists)
    }

    /// Returns what the file held before; `None` if it was made.
    fn set_title<M: FileModel>(
        &self,
        meta: &RelPath,
        title: &str,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        match self.read_bytes(meta) {
            Ok((path, old)) => {
                // A broken file is left as it is.
                files::parse::<M>(&old, "")?;
                let new = files::edit(&old, |document| files::set_name(document, title))?;
                if new != old {
                    disk::write(&path, &new, disk::Existing::Replace)?;
                }
                Ok(Some(old))
            }
            Err(StoreError::Removed) if meta.name() == FOLDER_FILE => {
                let bytes = files::render_new(&Folder {
                    format: FORMAT,
                    name: title.to_owned(),
                    order: Vec::new(),
                    auth: Auth::Inherit,
                    headers: Vec::new(),
                    variables: Vec::new(),
                })?;
                self.write_new(meta, &bytes)?;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn restore(&self, meta: &RelPath, before: Option<Vec<u8>>) -> Result<(), StoreError> {
        let path = self.resolve(meta)?;
        match before {
            Some(bytes) => disk::write(&path, &bytes, disk::Existing::Replace)?,
            // Made just now.
            None => fs::remove_file(path)?,
        }
        Ok(())
    }

    /// Moves a request or folder into `folder`, at `index` among its children if given.
    pub fn move_to(
        &self,
        rel: &RelPath,
        folder: &RelPath,
        index: Option<usize>,
        data: &mut dyn PathData,
    ) -> Result<Moved, StoreError> {
        let item = self.item(rel)?;
        self.check_folder(folder)?;
        if item == Item::Environment || folder.starts_with(rel) {
            return Err(StoreError::NotAllowed);
        }
        self.refuse_newer(rel)?;
        let height = if item == Item::Folder {
            self.height(rel)?
        } else {
            0
        };
        if folder.depth() + height > MAX_DEPTH {
            return Err(StoreError::TooDeep);
        }
        let from_folder = rel.parent();
        let to = if *folder == from_folder {
            rel.clone()
        } else {
            let to = self.moved_path(rel, item, folder)?;
            data.claim(&to)?;
            disk::rename_new(self.move_new, &self.resolve(rel)?, &self.resolve(&to)?)?;
            to
        };
        let mut order_saved = true;
        if *folder != from_folder {
            order_saved &= self.rename_in_order(&from_folder, rel.name(), None).is_ok();
        }
        order_saved &= match index {
            Some(index) => self.place_in_order(folder, to.name(), index).is_ok(),
            None if *folder != from_folder => self.append_to_order(folder, to.name()).is_ok(),
            None => true,
        };
        let local_saved = to == *rel || data.moved(rel, &to).is_ok();
        Ok(Moved {
            from: rel.clone(),
            to,
            order_saved,
            local_saved,
        })
    }

    fn moved_path(&self, rel: &RelPath, item: Item, to: &RelPath) -> Result<RelPath, StoreError> {
        if item != Item::Folder {
            return self.free_child(to, load::stem(rel.name()), ".toml");
        }
        // At the root that name is where the environments are.
        if to.is_root() && fold(rel.name()) == ENVIRONMENTS {
            return self.free_child(to, &slug(rel.name(), "folder"), "");
        }
        self.free_child(to, rel.name(), "")
    }

    /// Levels of folders in `rel`, itself included.
    fn height(&self, rel: &RelPath) -> Result<usize, StoreError> {
        let mut pending = vec![(self.resolve(rel)?, 1)];
        let (mut height, mut seen) = (1, 0);
        while let Some((path, level)) = pending.pop() {
            height = height.max(level);
            for entry in fs::read_dir(path)? {
                seen += 1;
                if seen > load::MAX_ENTRIES || level > MAX_DEPTH {
                    return Err(StoreError::TooLarge);
                }
                let entry = entry?;
                // Not true for a link to a folder.
                if entry.file_type()?.is_dir() {
                    pending.push((entry.path(), level + 1));
                }
            }
        }
        Ok(height)
    }

    /// A copy beside the original, named `… copy`.
    pub fn duplicate(&self, rel: &RelPath, data: &mut dyn PathData) -> Result<Created, StoreError> {
        let item = self.item(rel)?;
        self.refuse_newer(rel)?;
        let parent = rel.parent();
        let (path, stamp) = match item {
            Item::Folder => self.duplicate_folder(rel, data)?,
            Item::Request | Item::Environment => {
                if item == Item::Request && self.count_requests() >= MAX_REQUESTS {
                    return Err(StoreError::TooLarge);
                }
                let (_, old) = self.read_bytes(rel)?;
                let fallback = load::stem(rel.name());
                let name = if item == Item::Request {
                    files::parse::<Request>(&old, fallback)?.model.name
                } else {
                    files::parse::<Environment>(&old, fallback)?.model.name
                };
                let name = format!("{name} copy");
                let new = files::edit(&old, |document| files::set_name(document, &name))?;
                let path = self.free_child(&parent, &slug(&name, "request"), ".toml")?;
                data.claim(&path)?;
                let stamp = self.write_new(&path, &new)?;
                (path, stamp)
            }
        };
        let order_saved = item == Item::Environment || self.insert_after(rel, &path).is_ok();
        Ok(Created {
            path,
            stamp,
            order_saved,
        })
    }

    fn insert_after(&self, original: &RelPath, copy: &RelPath) -> Result<(), StoreError> {
        let folder = original.parent();
        let children = self.children(&folder)?;
        let others: Vec<&String> = children.iter().filter(|c| *c != copy.name()).collect();
        match others.iter().position(|c| *c == original.name()) {
            Some(at) => self.place_in_order(&folder, copy.name(), at + 1),
            None => Ok(()),
        }
    }

    /// Copied beside the target under a temporary name, so a half copy never shows.
    fn duplicate_folder(
        &self,
        rel: &RelPath,
        data: &mut dyn PathData,
    ) -> Result<(RelPath, Stamp), StoreError> {
        let source = self.resolve(rel)?;
        let parent = rel.parent();
        let fallback = rel.name();
        let title = match disk::read(&source.join(FOLDER_FILE)) {
            Ok(bytes) => files::parse::<Folder>(&bytes, fallback)?.model.name,
            Err(_) => fallback.to_owned(),
        };
        let title = format!("{title} copy");
        let temporary = tempfile::Builder::new()
            .prefix(disk::TEMPORARY_PREFIX)
            .tempdir_in(self.resolve(&parent)?)?;
        let limit = MAX_REQUESTS.saturating_sub(self.count_requests());
        copy_tree(&source, temporary.path(), limit)?;
        let meta = temporary.path().join(FOLDER_FILE);
        let bytes = match disk::read(&meta) {
            Ok(old) => files::edit(&old, |document| files::set_name(document, &title))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => files::render_new(&Folder {
                format: FORMAT,
                name: title.clone(),
                order: Vec::new(),
                auth: Auth::Inherit,
                headers: Vec::new(),
                variables: Vec::new(),
            })?,
            Err(error) => return Err(error.into()),
        };
        disk::write(&meta, &bytes, disk::Existing::Replace)?;
        let path = self.free_child(&parent, &slug(&title, "folder"), "")?;
        data.claim(&path)?;
        disk::rename_new(self.move_new, temporary.path(), &self.resolve(&path)?)?;
        // It has its real name now; nothing is left to remove.
        let _ = temporary.keep();
        Ok((path, Stamp::of(&bytes)))
    }

    fn deletable(&self, rel: &RelPath) -> Result<Item, StoreError> {
        let item = self.item(rel)?;
        self.refuse_newer(rel)?;
        Ok(item)
    }

    fn forget_in_order(&self, rel: &RelPath, item: Item) -> Deleted {
        let order_saved = item == Item::Environment
            || self
                .rename_in_order(&rel.parent(), rel.name(), None)
                .is_ok();
        Deleted::Done { order_saved }
    }

    /// Moves to the Recycle Bin.
    pub fn delete(&self, rel: &RelPath, bin: &dyn RecycleBin) -> Result<Deleted, StoreError> {
        let item = self.deletable(rel)?;
        match bin.recycle(&self.resolve(rel)?)? {
            Recycled::Recycled => Ok(self.forget_in_order(rel, item)),
            Recycled::NotPossible => Ok(Deleted::NoRecycleBin),
        }
    }

    /// Only after the user agreed to it. Links inside are removed, not what they lead to.
    pub fn delete_permanently(&self, rel: &RelPath) -> Result<Deleted, StoreError> {
        let item = self.deletable(rel)?;
        let path = self.resolve(rel)?;
        if item == Item::Folder {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(self.forget_in_order(rel, item))
    }
}

fn refuse_newer_file(path: &Path) -> Result<(), StoreError> {
    // Unreadable or broken: the format can't be told and the bytes are not changed.
    let Ok(bytes) = disk::read(path) else {
        return Ok(());
    };
    match files::edit(&bytes, |_| {}) {
        Err(error @ FileError::Newer(_)) => Err(error.into()),
        _ => Ok(()),
    }
}

/// Plain files and folders only.
fn copy_tree(source: &Path, target: &Path, max_requests: usize) -> Result<(), StoreError> {
    let mut pending = vec![(source.to_path_buf(), target.to_path_buf(), 0)];
    let (mut seen, mut bytes, mut requests) = (0, 0, 0);
    while let Some((from, to, level)) = pending.pop() {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if kind.is_symlink() || text.starts_with(disk::TEMPORARY_PREFIX) {
                continue;
            }
            seen += 1;
            if seen > load::MAX_ENTRIES || level > MAX_DEPTH {
                return Err(StoreError::TooLarge);
            }
            let next = to.join(&name);
            if kind.is_dir() {
                fs::create_dir(&next)?;
                pending.push((entry.path(), next, level + 1));
                continue;
            }
            bytes += entry.metadata()?.len();
            requests += usize::from(load::is_toml(&text) && fold(&text) != FOLDER_FILE);
            if bytes > load::MAX_TOTAL || requests > max_requests {
                return Err(StoreError::TooLarge);
            }
            // Never over an earlier file of the copy: two names may be one here.
            let mut from = fs::File::open(entry.path())?;
            let mut copy = fs::File::options()
                .write(true)
                .create_new(true)
                .open(next)?;
            io::copy(&mut from, &mut copy)?;
        }
    }
    Ok(())
}
