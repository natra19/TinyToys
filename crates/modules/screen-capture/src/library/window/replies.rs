//! What the worker found or did.

use std::path::PathBuf;

use super::{Confirm, Inner, Request, Shown};
use crate::library::items::Listing;
use crate::library::names;
use crate::library::worker::{Key, Purpose, Reply};

const RECYCLED: &str = "Moved to the Recycle Bin.";
const NOT_DELETED: &str = "Couldn\u{2019}t delete the file.";
const NOT_COPIED: &str = "Clipboard is busy. Try again.";
const NOT_OPENED: &str = "Couldn\u{2019}t open it.";
const NOT_SHOWN: &str = "Couldn\u{2019}t show the folder.";
const NO_FOLDER: &str = "The folder is not there yet.";
const NOT_READ: &str = "Couldn\u{2019}t read the picture.";
const NOT_RENAMED: &str = "Couldn\u{2019}t rename the file.";

impl Inner {
    pub(super) fn reply(&self, reply: Reply) {
        match reply {
            Reply::Listed {
                generation,
                listing,
                today,
            } => {
                if generation == self.state.borrow().generation {
                    self.listed(listing, today);
                }
            }
            Reply::Copied(true) => self.toast("Copied"),
            Reply::Copied(false) => self.toast(NOT_COPIED),
            Reply::Recycled {
                done,
                cannot,
                failed,
            } => self.recycled(done, cannot, failed),
            Reply::Deleted { done, failed } => {
                let said = if failed > 0 { NOT_DELETED } else { "Deleted." };
                self.removed(done);
                self.toast(said);
                self.rescan();
            }
            Reply::Renamed { from, to, result } => self.renamed(from, to, result),
            Reply::Loaded {
                path,
                purpose,
                picture,
            } => self.loaded(path, purpose, picture),
            Reply::Opened(false) => self.toast(NOT_OPENED),
            Reply::Shown(false) => self.toast(NOT_SHOWN),
            Reply::Opened(true) | Reply::Shown(true) => {}
            Reply::NoFolder => self.toast(NO_FOLDER),
            Reply::Thumbnail {
                key,
                side,
                image,
                length,
            } => {
                let image = image.map(|image| {
                    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        &image.rgba,
                        image.width,
                        image.height,
                    );
                    slint::Image::from_rgba8(buffer)
                });
                self.state.borrow_mut().cache.insert(
                    key,
                    Shown {
                        side,
                        image,
                        length,
                    },
                );
                self.paint();
            }
        }
    }

    fn listed(&self, listing: Listing, today: tt_core::convert::LocalTime) {
        let close_menu = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            state.items = listing.items;
            state.unreadable = listing.unreadable;
            state.folder_count = listing.folders;
            state.today = today;
            state.loaded = true;
            let items = &state.items;
            let known = |path: &std::path::Path| items.iter().any(|item| item.path == path);
            state.selection.retain(known);
            if state.cursor.as_deref().is_some_and(|path| !known(path)) {
                state.cursor = None;
            }
            if state.renaming.as_deref().is_some_and(|path| !known(path)) {
                state.renaming = None;
            }
            !state.menu.is_empty() && !state.menu.iter().all(|path| known(path))
        };
        if close_menu {
            self.close_menu();
        }
        self.relayout();
    }

    /// Takes files that are gone out of the list at once.
    fn removed(&self, gone: Vec<PathBuf>) {
        {
            let mut state = self.state.borrow_mut();
            state.items.retain(|item| !gone.contains(&item.path));
            state
                .selection
                .retain(|path| !gone.iter().any(|g| g == path));
            if state.cursor.as_ref().is_some_and(|c| gone.contains(c)) {
                state.cursor = None;
            }
        }
        self.relayout();
        if !gone.is_empty() {
            self.send(Request::Gone(gone));
        }
    }

    fn recycled(&self, done: Vec<PathBuf>, cannot: Vec<PathBuf>, failed: usize) {
        let moved = done.len();
        self.removed(done);
        let asked = cannot.len();
        if failed > 0 {
            self.toast(NOT_DELETED);
        } else if moved == 1 {
            self.toast(RECYCLED);
        } else if moved > 1 {
            self.toast(&format!("{moved} files moved to the Recycle Bin."));
        }
        if asked > 0 {
            // a question already open is not swapped under the user's finger
            if self.state.borrow().confirm.is_some() {
                self.toast(NOT_DELETED);
            } else {
                let title = if asked == 1 {
                    "Delete the file for good?".to_owned()
                } else {
                    format!("Delete {asked} files for good?")
                };
                let body = "There is no Recycle Bin for this. It can\u{2019}t be undone.";
                self.ask(Confirm::ForGood(cannot), &title, body, "Delete");
            }
        }
        self.rescan();
    }

    fn renamed(&self, from: PathBuf, to: PathBuf, result: Result<(), std::io::ErrorKind>) {
        if let Err(kind) = result {
            if kind == std::io::ErrorKind::AlreadyExists
                && self.state.borrow().renaming.as_ref() == Some(&from)
            {
                self.ui.set_rename_error(names::TAKEN.into());
            } else {
                self.end_rename();
                self.toast(NOT_RENAMED);
            }
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            if let Some(item) = state.items.iter_mut().find(|item| item.path == from) {
                let key = |path: &PathBuf| Key {
                    path: path.clone(),
                    modified: item.modified,
                    bytes: item.bytes,
                };
                // the picture is the same
                if let Some(shown) = state.cache.take(&key(&from)) {
                    state.cache.insert(key(&to), shown);
                }
                item.name = to
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                item.path.clone_from(&to);
            }
            state.selection.rename(&from, &to);
            if state.cursor.as_ref() == Some(&from) {
                state.cursor = Some(to.clone());
            }
        }
        self.end_rename();
        self.relayout();
        self.send(Request::Gone(vec![from]));
        self.rescan();
    }

    fn loaded(&self, path: PathBuf, purpose: Purpose, picture: Option<tt_core::capture::Picture>) {
        let Some(picture) = picture else {
            self.toast(NOT_READ);
            return;
        };
        let taken = {
            let state = self.state.borrow();
            let item = state.items.iter().find(|item| item.path == path);
            item.map_or(state.today, |item| item.when)
        };
        self.send(Request::Picture {
            purpose,
            path,
            picture,
            taken,
        });
    }
}
