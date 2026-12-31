//! The add picker: searching, adding, Browse, and the app list it reads while it is up.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tt_core::quick_access::{AddError, Item, ItemRef, Target, shorten_path, text};
use tt_win::shell_items::{Icon, ShellTarget};

use super::Session;
use crate::state::Apps;
use crate::view::{PICKER_ICON, Picture, icon_px, slint_image};

impl Session {
    pub(super) fn open_picker(&self, group: Option<usize>, replace: Option<ItemRef>) {
        if self.read_only.get().is_some() {
            return;
        }
        self.stop_apps();
        let opened = self.change(|state| {
            state.card = None;
            state.menu = None;
            state.rename = None;
            state.picker = Some(state.new_picker(group, replace));
        });
        if opened.is_some() {
            self.read_apps();
        }
    }

    pub(super) fn close_picker(&self) {
        self.stop_apps();
        self.change(|state| state.picker = None);
        self.refocus();
    }

    /// Tells the app worker to stop.
    pub(super) fn stop_apps(&self) {
        self.apps_stopped.borrow().store(true, Ordering::Relaxed);
    }

    /// Reads the installed apps, then their icons, only while the picker is up.
    fn read_apps(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let stopped = Arc::new(AtomicBool::new(false));
        *self.apps_stopped.borrow_mut() = stopped.clone();
        let (shell, relay, id) = (inner.desktop.shell(), inner.relay(), self.id);
        let size = icon_px(PICKER_ICON, self.screen.scale);
        let cached: Vec<ShellTarget> = inner
            .icons
            .borrow()
            .keys()
            .filter(|(_, at)| *at == size)
            .map(|(target, _)| target.clone())
            .collect();
        inner.desktop.spawn(Box::new(move || {
            let apps = shell.apps();
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            let targets: Vec<ShellTarget> = apps
                .iter()
                .flatten()
                .map(|app| ShellTarget::App(app.app_id.clone()))
                .filter(|target| !cached.contains(target))
                .collect();
            let flag = stopped.clone();
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id)
                    && !flag.load(Ordering::Relaxed)
                {
                    session.apps_read(apps);
                }
            }));
            for target in targets {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let Icon::Image(image) = shell.icon(&target, size) else {
                    continue;
                };
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        let picture = Picture {
                            image: slint_image(&image),
                            shadow: Default::default(),
                        };
                        inner.icons.borrow_mut().insert((target, size), picture);
                        session.render();
                    }
                }));
            }
        }));
    }

    fn apps_read(&self, apps: Option<Vec<tt_win::shell_items::App>>) {
        self.change(|state| {
            if let Some(picker) = &mut state.picker {
                picker.apps = match apps {
                    Some(apps) => Apps::Ready(Rc::new(apps)),
                    None => Apps::Failed,
                };
            }
        });
    }

    pub(super) fn picker_search(&self, query: &str) {
        self.change(|state| {
            if let Some(picker) = &mut state.picker {
                picker.search(query);
            }
        });
    }

    pub(super) fn picker_step(&self, down: bool) {
        self.change(|state| {
            if let Some(picker) = &mut state.picker {
                picker.step(down);
            }
        });
    }

    /// The `index`th of the places `Add to` offers.
    pub(super) fn picker_target(&self, index: usize) {
        self.change(|state| {
            let target = state.targets().get(index).map(|(group, _)| *group);
            if let (Some(picker), Some(target)) = (&mut state.picker, target) {
                picker.target = target;
            }
        });
    }

    /// Enter or a click: adds the row, and the picker stays open.
    pub(super) fn picker_choose(&self, row: Option<usize>) {
        let chosen = self
            .state
            .borrow()
            .as_ref()
            .and_then(|state| state.picker.as_ref())
            .and_then(|picker| {
                let row = row.unwrap_or(picker.selected);
                let item = picker.entries().get(row)?.item();
                Some((item, picker.target, picker.replace, row))
            });
        let Some((item, group, replace, row)) = chosen else {
            return;
        };
        self.change(|state| {
            if let Some(picker) = &mut state.picker {
                picker.selected = row;
            }
        });
        match replace {
            Some(at) => self.replace_item(at, item),
            None => self.add(group, item),
        }
    }

    /// Adds to the folder `Add to` names, else to Pinned. A row marked `Added` does nothing.
    pub(super) fn add(&self, group: Option<usize>, item: Item) {
        let added = self.change(|state| state.editor.pin_item(group, item));
        match added {
            Some(Ok(added)) => self.edited(Some(added.message)),
            Some(Err(AddError::AlreadyAdded)) => {
                self.show_error(text::ALREADY_ADDED.to_owned());
            }
            Some(Err(AddError::NotFound)) | None => {}
        }
    }

    /// The new place of a missing item; the picker closes once it has one.
    pub(super) fn replace_item(&self, at: ItemRef, found: Item) {
        let located = self.change(|state| state.editor.locate(at, found));
        match located {
            Some(Ok(message)) => {
                if self
                    .state
                    .borrow()
                    .as_ref()
                    .is_some_and(|state| state.picker.is_some())
                {
                    self.close_picker();
                }
                self.edited(Some(message));
            }
            Some(Err(AddError::AlreadyAdded)) => {
                self.show_error(text::ALREADY_ADDED.to_owned());
            }
            Some(Err(AddError::NotFound)) | None => {}
        }
    }

    pub(super) fn browse(&self, folder: bool) {
        let group = self
            .state
            .borrow()
            .as_ref()
            .and_then(|state| state.picker.as_ref().map(|picker| picker.target));
        if let Some(group) = group {
            self.ask_path(folder, move |session, path| {
                let item = session.path_item(folder, &path);
                session.add(group, item);
            });
        }
    }

    pub(super) fn path_item(&self, folder: bool, path: &std::path::Path) -> Item {
        let shell = self.inner.upgrade().map(|inner| inner.desktop.shell());
        let stored = shorten_path(&path.to_string_lossy(), |name| {
            shell.as_ref().and_then(|shell| shell.known_folder(name))
        });
        let target = if folder {
            Target::Folder(stored)
        } else {
            Target::File(stored)
        };
        Item::new(target, None)
    }

    /// The Windows dialog, owned by the popup; losing the focus to it does not close.
    pub(super) fn ask_path(
        &self,
        folder: bool,
        done: impl FnOnce(&Session, PathBuf) + Send + 'static,
    ) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        if self.dialog.borrow().is_some() {
            return;
        }
        let relay = inner.relay();
        let id = self.id;
        // set before the dialog can take the focus
        *self.dialog.borrow_mut() = Some(Box::new(|| {}));
        let closer = inner.desktop.pick_path(
            self.handle.get(),
            folder,
            Box::new(move |path| {
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        session.dialog_closed();
                        if let Some(path) = path {
                            done(&session, path);
                        }
                    }
                }));
            }),
        );
        match closer {
            Some(closer) => {
                if self.dialog.borrow().is_some() {
                    *self.dialog.borrow_mut() = Some(closer);
                }
            }
            None => *self.dialog.borrow_mut() = None,
        }
    }

    fn dialog_closed(&self) {
        self.dialog.borrow_mut().take();
        // the dialog had the focus
        if self.handle.get() != 0
            && let Some(inner) = self.inner.upgrade()
        {
            inner
                .desktop
                .switch_to(self.handle.get(), std::process::id());
        }
    }
}
