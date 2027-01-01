//! What the user does with the mouse and the keyboard.

use std::path::{Path, PathBuf};
use std::time::Duration;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::menu::menu;
use super::{Confirm, Inner, Request};
use crate::library::items::{Item, Kind, Tab};
use crate::library::names;
use crate::library::worker::{Job, Key, Purpose};

const TABS: [Tab; 3] = [Tab::All, Tab::Pictures, Tab::Recordings];

impl Inner {
    fn path_at(&self, index: i32) -> Option<PathBuf> {
        let index = usize::try_from(index).ok()?;
        self.state.borrow().at(index).map(|item| item.path.clone())
    }

    fn item(&self, path: &Path) -> Option<Item> {
        let state = self.state.borrow();
        state.items.iter().find(|item| item.path == path).cloned()
    }

    /// A left click: opens, or selects while something is selected or a modifier is down.
    pub(crate) fn clicked(&self, index: i32, control: bool, shift: bool) {
        let Some(path) = self.path_at(index) else {
            return;
        };
        self.end_rename();
        let open = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let before = state.cursor.replace(path.clone());
            let mut selection = std::mem::take(&mut state.selection);
            let mut open = false;
            if shift {
                selection.range(&state.order(), &path, before.as_deref());
            } else if control || !selection.is_empty() {
                selection.toggle(&path);
            } else {
                open = true;
            }
            state.selection = selection;
            open
        };
        self.paint();
        if open {
            self.open_item(&path);
        }
    }

    /// The check mark of a tile.
    pub(crate) fn check(&self, index: i32, shift: bool) {
        self.clicked(index, true, shift);
    }

    pub(crate) fn open_item(&self, path: &Path) {
        let Some(item) = self.item(path) else {
            return;
        };
        match item.kind {
            Kind::Picture => self.load(item.path, Purpose::Edit),
            Kind::Video => {
                let key = Key {
                    path: item.path.clone(),
                    modified: item.modified,
                    bytes: item.bytes,
                };
                let length = self
                    .state
                    .borrow_mut()
                    .cache
                    .get(&key)
                    .and_then(|shown| shown.length);
                self.send(Request::Trim {
                    path: item.path,
                    bytes: item.bytes,
                    length: length.unwrap_or(Duration::ZERO),
                });
            }
            // there is no editor for it
            Kind::Gif => self.job(Job::Open(item.path)),
        }
    }

    fn load(&self, path: PathBuf, purpose: Purpose) {
        self.job(Job::Load { path, purpose });
    }

    /// The menu of the tile at `index`, at a point of the window.
    pub(crate) fn open_menu(&self, index: i32, at: (f32, f32)) {
        let Some(path) = self.path_at(index) else {
            return;
        };
        self.end_rename();
        let (targets, one) = {
            let mut state = self.state.borrow_mut();
            // on a tile outside the selection, the menu is about that tile alone
            if !state.selection.contains(&path) {
                state.selection.clear();
            }
            state.cursor = Some(path.clone());
            let targets = if state.selection.len() > 1 {
                state.targets()
            } else {
                vec![path]
            };
            let one = (targets.len() == 1)
                .then(|| state.items.iter().find(|item| item.path == targets[0]))
                .flatten()
                .map(|item| item.kind);
            state.menu.clone_from(&targets);
            (targets, one)
        };
        if targets.is_empty() {
            return;
        }
        self.paint();
        self.ui
            .set_menu_items(ModelRc::new(VecModel::from(menu(&self.ui, one))));
        self.ui.set_menu_x(at.0);
        self.ui.set_menu_y(at.1);
        self.ui.set_menu_open(true);
    }

    pub(crate) fn close_menu(&self) {
        self.ui.set_menu_open(false);
        self.ui.invoke_focus_grid();
    }

    pub(crate) fn picked(&self, id: &str) {
        let targets = std::mem::take(&mut self.state.borrow_mut().menu);
        let Some(first) = targets.first().cloned() else {
            return;
        };
        match id {
            "edit" => self.open_item(&first),
            "open" => self.job(Job::Open(first)),
            "copy" => self.copy(targets),
            "copy-path" => {
                let text: Vec<_> = targets
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect();
                self.job(Job::CopyText(text.join("\r\n")));
            }
            "pin" => self.load(first, Purpose::Pin),
            "read" => self.load(first, Purpose::Read),
            "rename" => self.start_rename(&first),
            "reveal" => self.job(Job::Reveal(first)),
            "delete" => self.delete_files(targets),
            _ => tracing::warn!("unknown entry of the captures menu"),
        }
    }

    /// One picture as a capture's `Copy` puts it; anything else as files.
    pub(super) fn copy(&self, targets: Vec<PathBuf>) {
        match targets.as_slice() {
            [] => {}
            [path] if Kind::of(path) == Some(Kind::Picture) => {
                self.job(Job::CopyPicture(path.clone()));
            }
            _ => self.job(Job::CopyFiles(targets)),
        }
    }

    pub(crate) fn copy_files(&self) {
        let targets = self.state.borrow().targets();
        if !targets.is_empty() {
            self.job(Job::CopyFiles(targets));
        }
    }

    pub(crate) fn delete(&self) {
        let targets = self.state.borrow().targets();
        self.delete_files(targets);
    }

    fn delete_files(&self, targets: Vec<PathBuf>) {
        match targets.len() {
            0 => {}
            1 => self.job(Job::Recycle(targets)),
            count => {
                let title = format!("Move {count} files to the Recycle Bin?");
                self.ask(Confirm::Recycle(targets), &title, "", "Move");
            }
        }
    }

    pub(super) fn ask(&self, confirm: Confirm, title: &str, body: &str, yes: &str) {
        self.state.borrow_mut().confirm = Some(confirm);
        self.ui.set_confirm_body(body.into());
        self.ui.set_confirm_text(yes.into());
        self.ui.set_confirm_title(title.into());
    }

    pub(crate) fn confirmed(&self) {
        let confirm = self.state.borrow_mut().confirm.take();
        match confirm {
            Some(Confirm::Recycle(paths)) => self.job(Job::Recycle(paths)),
            Some(Confirm::ForGood(paths)) => self.job(Job::DeleteForGood(paths)),
            None => {}
        }
        self.cancelled();
    }

    pub(crate) fn cancelled(&self) {
        self.state.borrow_mut().confirm = None;
        self.ui.set_confirm_title("".into());
        self.ui.invoke_focus_grid();
    }

    pub(super) fn start_rename(&self, path: &Path) {
        let Some(item) = self.item(path) else {
            return;
        };
        let (stem, extension) = names::split(&item.name);
        self.ui.set_rename_text(stem.into());
        self.ui.set_rename_extension(extension.into());
        self.ui.set_rename_error("".into());
        {
            let mut state = self.state.borrow_mut();
            state.renaming = Some(item.path.clone());
            state.cursor = Some(item.path);
        }
        self.reveal_cursor();
        self.paint();
    }

    /// `Enter` in the name field.
    pub(crate) fn rename(&self, typed: &str) {
        let Some(from) = self.state.borrow().renaming.clone() else {
            return;
        };
        let Some(item) = self.item(&from) else {
            self.end_rename();
            return;
        };
        match names::new_name(typed, &item.name) {
            Err(error) => self.ui.set_rename_error(error.text().into()),
            Ok(None) => self.end_rename(),
            Ok(Some(name)) => {
                self.ui.set_rename_error("".into());
                let to = from.with_file_name(name);
                self.job(Job::Rename { from, to });
            }
        }
    }

    pub(crate) fn end_rename(&self) {
        if self.state.borrow_mut().renaming.take().is_some() {
            self.paint();
            self.ui.invoke_focus_grid();
        }
    }

    pub(crate) fn clear_selection(&self) {
        self.state.borrow_mut().selection.clear();
        self.paint();
        self.ui.invoke_focus_grid();
    }

    pub(crate) fn set_tab(&self, at: i32) {
        let Some(&tab) = usize::try_from(at).ok().and_then(|at| TABS.get(at)) else {
            return;
        };
        self.end_rename();
        {
            let mut state = self.state.borrow_mut();
            if state.tab == tab {
                return;
            }
            state.tab = tab;
            // what is not on the tab is not acted on
            state.selection.clear();
            state.cursor = None;
        }
        self.ui.set_tab(at);
        self.ui.set_scroll_y(0.0);
        self.relayout();
    }

    pub(crate) fn search(&self, query: &str) {
        self.end_rename();
        {
            let mut state = self.state.borrow_mut();
            if state.query == query {
                return;
            }
            query.clone_into(&mut state.query);
            state.selection.clear();
            state.cursor = None;
        }
        self.ui.set_query(query.into());
        self.ui.set_scroll_y(0.0);
        self.relayout();
    }

    pub(crate) fn open_folder(&self) {
        let folder = {
            let state = self.state.borrow();
            state.folders.of_tab(state.tab).cloned()
        };
        match folder {
            Some(folder) => self.job(Job::OpenFolder(folder)),
            None => self.toast("The folder is not there yet."),
        }
    }

    pub(crate) fn drag(&self, index: i32) {
        let Some(path) = self.path_at(index) else {
            return;
        };
        let files = {
            let state = self.state.borrow();
            if state.selection.contains(&path) {
                state.targets()
            } else {
                vec![path]
            }
        };
        let source = crate::native::handle(self.ui.window()).unwrap_or(0);
        let window = self.ui.as_weak();
        self.disk.drag(
            files,
            source,
            // the drag loop takes the button's release: tell Slint, or the press stays
            Box::new(move || {
                let _ = window.upgrade_in_event_loop(|ui| {
                    let window = ui.window();
                    window.dispatch_event(WindowEvent::PointerReleased {
                        position: slint::LogicalPosition::new(-1.0, -1.0),
                        button: PointerEventButton::Left,
                    });
                    window.dispatch_event(WindowEvent::PointerExited);
                });
            }),
        );
    }
}
