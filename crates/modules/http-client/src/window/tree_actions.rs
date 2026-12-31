//! What the user does in the tree: open, expand, search, the row menu, and the forms that
//! create, rename, move and delete.

use std::path::Path;

use tt_http::model::{Environment, Request};
use tt_http::store::{CollectionDir, RelPath, Stamp};

use super::Inner;
use super::asking::{Form, FormKind, Pick};
use super::books::{Change, Rewritten};
use super::state::{Dialog, Session};
use crate::collections::tree::{self, Row};
use crate::collections::{Target, cannot_read};
use crate::request::{Draft, MAX_TABS, TOO_MANY_TABS, empty_request};
use crate::trust::text;
use crate::ui::HttpData;
use slint::ComponentHandle;

/// The entries of a row's menu, by id.
pub(crate) fn menu_items(target: &Target) -> Vec<(&'static str, &'static str)> {
    let common = [
        ("rename", "Rename"),
        ("duplicate", "Duplicate"),
        ("move", "Move to…"),
        ("up", "Move up"),
        ("down", "Move down"),
        ("delete", "Delete…"),
    ];
    match target {
        Target::Request(..) => [("open", "Open")]
            .into_iter()
            .chain(common)
            .chain([("curl", "Copy as cURL")])
            .collect(),
        Target::Folder(..) => [
            ("settings", "Folder settings (auth, headers)…"),
            ("new-request", "New request"),
            ("new-folder", "New folder"),
        ]
        .into_iter()
        .chain(common)
        .collect(),
        Target::Collection(_) => vec![
            ("new-request", "New request"),
            ("new-folder", "New folder"),
            ("rename", "Rename"),
            ("show", "Show in Explorer"),
            ("close", "Close collection"),
            ("settings", "Settings (auth, headers)…"),
            ("export", "Export…"),
        ],
        Target::Missing(_) => vec![("locate", "Locate…"), ("close", "Close collection")],
    }
}

/// What a rename rewrites the title of.
#[derive(Clone, Copy)]
pub(super) enum Titled {
    Request,
    Environment,
    Other,
}

impl Titled {
    pub(super) fn stamp(self, dir: &CollectionDir, rel: &RelPath) -> Option<Stamp> {
        match self {
            Self::Request => dir.read::<Request>(rel).ok().map(|file| file.stamp),
            Self::Environment => dir.read::<Environment>(rel).ok().map(|file| file.stamp),
            Self::Other => None,
        }
    }

    pub(super) fn read(
        self,
        dir: &CollectionDir,
        rel: &RelPath,
        before: Stamp,
    ) -> Option<Rewritten> {
        let (after, name, model) = match self {
            Self::Request => {
                let file = dir.read::<Request>(rel).ok()?;
                (file.stamp, file.model.name.clone(), Some(file.model))
            }
            Self::Environment => {
                let file = dir.read::<Environment>(rel).ok()?;
                (file.stamp, file.model.name, None)
            }
            Self::Other => return None,
        };
        Some(Rewritten {
            before,
            after,
            name,
            model,
        })
    }
}

impl Inner {
    fn rows(&self) -> Vec<Row> {
        tree::rows(&self.state.borrow().books).0
    }

    fn selected_row(&self) -> Option<(usize, Vec<Row>)> {
        let rows = self.rows();
        let state = self.state.borrow();
        let selected = state.books.selected.as_ref()?;
        let at = rows.iter().position(|row| row.target == *selected)?;
        drop(state);
        Some((at, rows))
    }

    pub(crate) fn act_on_tree(&self, name: &str, at: usize) -> bool {
        match name {
            "tree-click" => self.click_row(at, false),
            "tree-double" => self.click_row(at, true),
            "tree-menu" => {
                if let Some(row) = self.rows().get(at) {
                    {
                        let mut state = self.state.borrow_mut();
                        state.books.selected = Some(row.target.clone());
                        state.menu = Some(row.target.clone());
                    }
                    self.ui.global::<HttpData<'_>>().set_menu_open(true);
                }
                true
            }
            "tree-select-by" => {
                let rows = self.rows();
                let down = at == 1;
                let now = self.selected_row().map(|(at, _)| at);
                let next = match now {
                    Some(now) if down => (now + 1).min(rows.len().saturating_sub(1)),
                    Some(now) => now.saturating_sub(1),
                    None => 0,
                };
                self.state.borrow_mut().books.selected = rows.get(next).map(|r| r.target.clone());
                true
            }
            // Left and Right: close and open
            "tree-expand" => {
                if let Some((row, rows)) = self.selected_row() {
                    self.expand(&rows[row], at == 1);
                }
                true
            }
            "tree-enter" => {
                if let Some((row, _)) = self.selected_row() {
                    self.click_row(row, true);
                }
                true
            }
            "tree-key" => {
                let item = [
                    "rename",
                    "duplicate",
                    "move",
                    "up",
                    "down",
                    "delete",
                    "menu",
                ];
                let (Some(id), Some(target)) =
                    (item.get(at), self.state.borrow().books.selected.clone())
                else {
                    return true;
                };
                if *id == "menu" {
                    let row = self.selected_row().map_or(0, |(row, _)| row);
                    return self.act_on_tree("tree-menu", row);
                }
                if menu_items(&target).iter().any(|(known, _)| known == id) {
                    self.tree_command(&target, id);
                }
                true
            }
            "menu-pick" => {
                let menu = self.state.borrow_mut().menu.take();
                if let Some(menu) = menu
                    && let Some((id, _)) = menu_items(&menu).get(at)
                {
                    self.tree_command(&menu, id);
                }
                true
            }
            "new-collection" => self.ask(Dialog::Form(Form {
                field: Some("Name"),
                note: "A folder for its files is made in the collections folder.".to_owned(),
                ..Form::new(FormKind::NewCollection, "New collection", "Create")
            })),
            "open-collection" => {
                let token = self.number();
                self.state.borrow_mut().picking = Some((token, Pick::Collection));
                self.services.desktop.choose_folder(token, self.ui.window());
                true
            }
            "search-clear" => {
                self.state.borrow_mut().books.query.clear();
                true
            }
            _ => false,
        }
    }

    fn click_row(&self, at: usize, keep: bool) -> bool {
        let rows = self.rows();
        let Some(row) = rows.get(at) else {
            return true;
        };
        self.state.borrow_mut().books.selected = Some(row.target.clone());
        match &row.target {
            Target::Request(..) => self.open_request(&row.target, keep),
            Target::Collection(_) | Target::Folder(..) => self.expand(row, !row.expanded),
            Target::Missing(path) => {
                let message = format!("This folder is not there: {}.", text::path(path));
                self.state.borrow_mut().tab().say(message, true);
            }
        }
        true
    }

    fn expand(&self, row: &Row, open: bool) {
        let Some(root) = row.target.root() else {
            return;
        };
        if row.kind == tree::REQUEST || row.expanded == open {
            return;
        }
        let rel = row.target.rel().to_string();
        if let Some(book) = self.state.borrow_mut().books.get_mut(root) {
            if open {
                book.expanded.insert(rel);
            } else {
                book.expanded.remove(&rel);
            }
        }
        self.save_open();
    }

    /// A single click opens a preview tab, which the next one replaces.
    pub(crate) fn open_request(&self, target: &Target, keep: bool) {
        let Target::Request(root, path) = target else {
            return;
        };
        let mut state = self.state.borrow_mut();
        state.history.open = false;
        state.env_open = false;
        state.settings_open = false;
        state.drawer_open = false;
        state.books.selected = Some(target.clone());
        let open = state.tabs.iter().position(|tab| {
            tab.draft.collection.as_ref() == Some(root) && tab.draft.path.as_ref() == Some(path)
        });
        if let Some(at) = open {
            state.active = at;
            if keep {
                state.tabs[at].draft.preview = false;
            }
            drop(state);
            self.save_tabs();
            return;
        }
        let Some(book) = state.books.get(root) else {
            return;
        };
        let Some(node) = book.request(path) else {
            return;
        };
        let file = match &node.file {
            Ok(file) => file.clone(),
            Err(error) => {
                let message = cannot_read(path.name(), error);
                state.tab().say(message, true);
                return;
            }
        };
        let local = book
            .key()
            .and_then(|key| self.local.lock().state.request_local(&key, path).cloned())
            .unwrap_or_default();
        let key = state.next_key();
        let mut tab = Session::new(
            key,
            Draft {
                request: file.model.clone(),
                local,
                collection: Some(root.clone()),
                path: Some(path.clone()),
                stamp: Some(file.stamp),
                preview: !keep,
                ..Draft::default()
            },
        );
        tab.base = Some(file.model);
        tab.newer = file.newer;
        if let Some(format) = tab.newer {
            tab.say(tt_http::store::FileError::Newer(format).to_string(), true);
        }
        let replaced = state
            .tabs
            .iter()
            .position(|old| old.draft.preview && !old.draft.unsaved && !old.busy())
            .or_else(|| {
                let current = state.current();
                (current.draft.is_pristine() && !current.busy()).then_some(state.active)
            });
        match replaced {
            Some(at) => {
                state.tabs[at] = tab;
                state.active = at;
            }
            None if state.tabs.len() >= MAX_TABS => {
                state.tab().say(TOO_MANY_TABS, true);
                return;
            }
            None => {
                state.tabs.push(tab);
                state.active = state.tabs.len() - 1;
            }
        }
        state.pane = 0;
        drop(state);
        self.save_tabs();
    }

    pub(super) fn name_of(&self, target: &Target) -> String {
        let row = self.rows().into_iter().find(|row| row.target == *target);
        if let Some(row) = row {
            return row.name;
        }
        // environments are not rows of the tree
        let state = self.state.borrow();
        let rel = target.rel();
        target
            .root()
            .and_then(|root| state.books.get(root))
            .and_then(|book| book.tree.environments.iter().find(|e| e.path == rel))
            .map_or_else(String::new, |environment| environment.name.clone())
    }

    pub(crate) fn tree_command(&self, target: &Target, id: &str) {
        match (id, target) {
            ("open", _) => self.open_request(target, true),
            ("curl", _) => {
                self.open_request(target, true);
                self.open_curl();
            }
            ("rename", _) => {
                let mut form = Form::new(FormKind::Rename(target.clone()), "Rename", "Rename");
                form.field = Some("Name");
                form.value = self.name_of(target);
                self.ask(Dialog::Form(form));
            }
            ("new-folder", _) => {
                let Some(root) = target.root() else { return };
                let mut form = Form::new(
                    FormKind::NewFolder(root.into(), target.rel()),
                    "New folder",
                    "Create",
                );
                form.field = Some("Name");
                self.ask(Dialog::Form(form));
            }
            ("new-request", _) => {
                let Some(root) = target.root().map(Path::to_owned) else {
                    return;
                };
                if let Some(book) = self.state.borrow_mut().books.get_mut(&root) {
                    book.expanded.insert(RelPath::root().to_string());
                    book.expanded.insert(target.rel().to_string());
                }
                let folder = target.rel();
                self.operate(&root, move |dir, data| {
                    let request = Request {
                        name: "New request".to_owned(),
                        ..empty_request()
                    };
                    dir.create_request(&folder, &request, data)
                        .map(|made| Change::Created(made.path))
                });
            }
            ("duplicate", _) => {
                let Some(root) = target.root() else { return };
                let rel = target.rel();
                self.operate(root, move |dir, data| {
                    dir.duplicate(&rel, data).map(|_| Change::Nothing)
                });
            }
            ("move", _) => self.open_move(target),
            ("settings", _) => {
                if let Some(root) = target.root() {
                    self.open_settings(root, target.rel());
                }
            }
            ("up" | "down", _) => self.reorder(target, id == "down"),
            ("delete", _) => self.ask_delete(target, false),
            ("export", Target::Collection(root)) => self.open_export(root),
            ("show", Target::Collection(root)) => {
                let file = root.join("collection.toml");
                self.services.desktop.reveal(file);
            }
            ("close", Target::Collection(root)) => self.close_collection(root),
            ("close", Target::Missing(path)) => {
                self.state.borrow_mut().books.missing.retain(|m| m != path);
                self.save_open();
            }
            ("locate", Target::Missing(path)) => {
                let token = self.number();
                self.state.borrow_mut().picking = Some((token, Pick::Locate(path.clone())));
                self.services.desktop.choose_folder(token, self.ui.window());
            }
            _ => {}
        }
    }
}
