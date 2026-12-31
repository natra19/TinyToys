//! Writing `order` into `collection.toml` or `folder.toml`.

use std::fs;

use super::CollectionDir;
use crate::model::{Auth, Collection, FORMAT, Folder};
use crate::store::StoreError;
use crate::store::files::{self, disk};
use crate::store::load::{self, COLLECTION_FILE, FOLDER_FILE};
use crate::store::names::{RelPath, fold};
use crate::store::order::sort_by_order;

impl CollectionDir {
    fn meta_file(&self, folder: &RelPath) -> Result<RelPath, StoreError> {
        let name = if folder.is_root() {
            COLLECTION_FILE
        } else {
            FOLDER_FILE
        };
        folder.join(name).ok_or(StoreError::NotAllowed)
    }

    fn listed(&self, folder: &RelPath) -> Result<Vec<String>, StoreError> {
        let meta = self.meta_file(folder)?;
        let order = if folder.is_root() {
            self.read::<Collection>(&meta)?.model.order
        } else {
            self.read::<Folder>(&meta)?.model.order
        };
        Ok(order)
    }

    /// The requests and folders of `folder`, in the order of the tree.
    pub(crate) fn children(&self, folder: &RelPath) -> Result<Vec<String>, StoreError> {
        let path = self.resolve(folder)?;
        let (names, _) = load::entry_names(&path, load::MAX_ENTRIES)?;
        let mut children: Vec<String> = names
            .into_iter()
            .filter(|name| !name.starts_with('.'))
            .filter(|name| {
                fs::symlink_metadata(path.join(name)).is_ok_and(|meta| {
                    if meta.is_dir() {
                        !(folder.is_root() && fold(name) == load::ENVIRONMENTS)
                    } else {
                        meta.is_file() && load::is_request_name(folder, name)
                    }
                })
            })
            .collect();
        let order = self.listed(folder).unwrap_or_default();
        sort_by_order(&mut children, &order, |name| name);
        Ok(children)
    }

    fn write_order(&self, folder: &RelPath, order: &[String]) -> Result<(), StoreError> {
        let meta = self.meta_file(folder)?;
        match self.read_bytes(&meta) {
            Ok((path, old)) => {
                // An invalid file is left as it is.
                if folder.is_root() {
                    files::parse::<Collection>(&old, "")?;
                } else {
                    files::parse::<Folder>(&old, "")?;
                }
                let new = files::edit(&old, |document| files::set_order(document, order))?;
                if new != old {
                    disk::write(&path, &new, disk::Existing::Replace)?;
                }
                Ok(())
            }
            Err(StoreError::Removed) if !folder.is_root() => {
                let bytes = files::render_new(&Folder {
                    format: FORMAT,
                    name: folder.name().to_owned(),
                    order: order.to_vec(),
                    auth: Auth::Inherit,
                    headers: Vec::new(),
                    variables: Vec::new(),
                })?;
                self.write_new(&meta, &bytes).map(drop)
            }
            Err(error) => Err(error),
        }
    }

    /// `names` in their new order; names that are not there are dropped.
    pub fn reorder(&self, folder: &RelPath, names: &[String]) -> Result<(), StoreError> {
        let children = self.children(folder)?;
        let mut order: Vec<String> = Vec::new();
        for name in names {
            if children.contains(name) && !order.contains(name) {
                order.push(name.clone());
            }
        }
        self.write_order(folder, &order)
    }

    /// Only a folder that already has an order gets the new name: else it follows by name.
    pub(super) fn append_to_order(&self, folder: &RelPath, name: &str) -> Result<(), StoreError> {
        let mut order = self.listed(folder).unwrap_or_default();
        if order.is_empty() {
            return Ok(());
        }
        order.retain(|listed| listed != name);
        order.push(name.to_owned());
        self.write_order(folder, &order)
    }

    /// Puts `name` at place `index` among the children of `folder`.
    pub(super) fn place_in_order(
        &self,
        folder: &RelPath,
        name: &str,
        index: usize,
    ) -> Result<(), StoreError> {
        let mut children = self.children(folder)?;
        children.retain(|child| child != name);
        children.insert(index.min(children.len()), name.to_owned());
        self.write_order(folder, &children)
    }

    /// Replaces `old` in the order by `new`, or takes it out.
    pub(super) fn rename_in_order(
        &self,
        folder: &RelPath,
        old: &str,
        new: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut order = self.listed(folder).unwrap_or_default();
        let exact = order.iter().position(|listed| listed == old);
        let folded = || order.iter().position(|listed| fold(listed) == fold(old));
        let Some(at) = exact.or_else(folded) else {
            return Ok(());
        };
        match new {
            Some(new) => order[at] = new.to_owned(),
            None => {
                order.remove(at);
            }
        }
        self.write_order(folder, &order)
    }
}
