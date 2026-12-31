//! The settings view of a collection or folder: opening it, editing it, showing it.

use std::path::Path;

use slint::{ModelRc, SharedString, VecModel};
use tt_http::model::{ApiKeyPlacement, Auth, Row};
use tt_http::store::RelPath;
use tt_http::store::local::SecretName;

use super::Inner;
use super::state::State;
use crate::collections::{Book, Target, cannot_read};
use crate::request::edit;
use crate::settings::{Meta, Settings};
use crate::trust::text;
use crate::ui::{EnvRow, HttpData, TableRow};

const UNSAVED_FIRST: &str = "Save or discard the changes first.";

/// The settings as the files have them now; `Err`: why they can't be edited.
fn meta_of(book: &Book, folder: &RelPath) -> Result<Meta, String> {
    let newer = |format: u32| tt_http::store::FileError::Newer(format).to_string();
    if folder.is_root() {
        let file = book.tree.file.as_ref();
        let file = file.map_err(|error| cannot_read("collection.toml", error))?;
        return match file.newer {
            Some(format) => Err(newer(format)),
            None => Ok(Meta::from(&file.model)),
        };
    }
    let node = book.folder(folder);
    let node = node.ok_or_else(|| "The folder is not there.".to_owned())?;
    match &node.file {
        None => Ok(Meta {
            name: node.name.clone(),
            auth: Auth::Inherit,
            headers: Vec::new(),
            variables: Vec::new(),
        }),
        Some(Err(error)) => Err(cannot_read("folder.toml", error)),
        Some(Ok(file)) => match file.newer {
            Some(format) => Err(newer(format)),
            None => Ok(Meta::from(&file.model)),
        },
    }
}

impl State {
    /// A folder that was renamed or moved takes its settings along.
    pub(super) fn follow_settings(&mut self, root: &Path, from: &RelPath, to: &RelPath) {
        let Some(settings) = self.settings.as_mut().filter(|s| s.root == root) else {
            return;
        };
        if settings.folder.is_root() {
            return;
        }
        if let Some(new) = settings.folder.moved(from, to) {
            settings.folder = new.clone();
            settings.variables.which = crate::environments::editor::Which::Folder(new);
        }
    }
}

impl Inner {
    /// Every view that stands in the place of the request.
    pub(super) fn close_views(&self) {
        let mut state = self.state.borrow_mut();
        state.env_open = false;
        state.settings_open = false;
    }

    pub(crate) fn open_settings(&self, root: &Path, folder: RelPath) {
        let kept = {
            let state = self.state.borrow();
            (state.settings.as_ref())
                .filter(|s| s.unsaved())
                .map(|s| s.root == root && s.folder == folder)
        };
        match kept {
            // its own changes are still there
            Some(true) => {}
            Some(false) => self.state.borrow_mut().tab().say(UNSAVED_FIRST, true),
            None => {
                if let Err(message) = self.read_settings(root, folder) {
                    self.state.borrow_mut().tab().say(message, true);
                    return;
                }
            }
        }
        let mut state = self.state.borrow_mut();
        state.settings_open = true;
        state.env_open = false;
        state.history.open = false;
        state.drawer_open = false;
    }

    pub(super) fn read_settings(&self, root: &Path, folder: RelPath) -> Result<(), String> {
        let settings = {
            let state = self.state.borrow();
            let book = state.books.get(root);
            let book = book.ok_or_else(|| "The collection is not open.".to_owned())?;
            let meta = meta_of(book, &folder)?;
            let held = self.local.lock();
            Settings::new(
                root.to_owned(),
                folder,
                meta,
                book.key().as_ref(),
                &held.secrets,
            )
        };
        self.state.borrow_mut().settings = Some(settings);
        Ok(())
    }

    /// Reads the files again, unless there are changes of its own.
    pub(super) fn refresh_settings(&self) {
        let (root, folder) = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            let Some(settings) = &mut state.settings else {
                return;
            };
            if settings.unsaved() {
                // a rename from the tree is not a change the edits would undo
                let book = state.books.get(&settings.root);
                if let Some(Ok(now)) = book.map(|book| meta_of(book, &settings.folder)) {
                    let renamed = Meta {
                        name: now.name.clone(),
                        ..settings.base.clone()
                    };
                    let ours =
                        settings.name == settings.base.name || settings.name.trim() == now.name;
                    if renamed == now && ours {
                        settings.name.clone_from(&now.name);
                        settings.base = now;
                    }
                }
                return;
            }
            (settings.root.clone(), settings.folder.clone())
        };
        if self.read_settings(&root, folder).is_err() {
            let mut state = self.state.borrow_mut();
            state.settings = None;
            state.settings_open = false;
        }
    }

    pub(super) fn with_settings(&self, work: impl FnOnce(&mut Settings)) {
        if let Some(settings) = &mut self.state.borrow_mut().settings {
            work(settings);
        }
    }

    /// `false`: not for the settings.
    pub(super) fn act_on_settings(&self, name: &str, at: usize) -> bool {
        if name == "inherit-open" {
            self.open_inherited();
            return true;
        }
        if !self.state.borrow().settings_open {
            return false;
        }
        if self.choose_auth(name, at) {
            return true;
        }
        match name {
            "auth-kind" => self.with_settings(|s| s.auth_spare.switch(&mut s.auth, at)),
            "placement" => self.with_settings(|s| {
                if let Auth::ApiKey { placement, .. } = &mut s.auth {
                    *placement = if at == 1 {
                        ApiKeyPlacement::Query
                    } else {
                        ApiKeyPlacement::Header
                    };
                }
            }),
            "reveal" => self.with_settings(|s| s.revealed ^= true),
            "set-toggle" => self.with_settings(|s| s.variables.toggle_secret(at)),
            "set-remove" => self.with_settings(|s| s.variables.remove(at)),
            "set-reveal" => self.with_settings(|s| {
                if let Some(row) = s.variables.rows.get_mut(at) {
                    row.revealed = !row.revealed;
                }
            }),
            "set-headers:toggle" => self.with_settings(|s| {
                if let Some(row) = s.headers.get_mut(at) {
                    row.enabled ^= true;
                }
            }),
            "set-headers:remove" => self.with_settings(|s| {
                if at < s.headers.len() {
                    s.headers.remove(at);
                }
            }),
            "set-save" => {
                self.save_settings(None, false);
            }
            "set-discard" => {
                let shown = (self.state.borrow().settings.as_ref())
                    .map(|s| (s.root.clone(), s.folder.clone()));
                if let Some((root, folder)) = shown
                    && let Err(message) = self.read_settings(&root, folder)
                {
                    self.state.borrow_mut().tab().say(message, true);
                }
            }
            "set-close" => {
                self.state.borrow_mut().settings_open = false;
                self.ui.invoke_hold_keyboard();
            }
            // `Close collection` or `Delete folder`
            "set-drop" => {
                let shown = (self.state.borrow().settings.as_ref())
                    .map(|s| (s.root.clone(), s.folder.clone()));
                match shown {
                    Some((root, folder)) if folder.is_root() => self.close_collection(&root),
                    Some((root, folder)) => {
                        self.ask_delete(&Target::Folder(root, folder), false);
                    }
                    None => {}
                }
            }
            _ => return false,
        }
        true
    }

    /// A field of the settings view; `false`: not one of them.
    pub(super) fn edit_settings_field(&self, field: &str, text: &str) -> bool {
        if !self.state.borrow().settings_open {
            return false;
        }
        if self.edit_auth(field, text) {
            return true;
        }
        let mut cell = field.splitn(3, ':');
        match (cell.next(), cell.next(), cell.next()) {
            (Some("set-name"), None, _) => self.with_settings(|s| text.clone_into(&mut s.name)),
            (Some("auth-name"), None, _) => {
                self.with_settings(|s| edit::set_auth_name(&mut s.auth, text));
            }
            (Some("auth-secret"), None, _) => {
                if self.settings_secret() != text {
                    self.with_settings(|s| {
                        edit::set_auth_secret(&mut s.auth, text);
                        s.typed = true;
                    });
                }
            }
            (Some("set"), Some(row), Some(column)) => {
                if let Ok(row) = row.parse::<usize>() {
                    let (name, value) = match column {
                        "name" => (Some(text), None),
                        _ => (None, Some(text)),
                    };
                    self.with_settings(|s| s.variables.edit(row, name, value));
                }
            }
            (Some("set-headers"), Some(row), Some(column)) => {
                if let Ok(row) = row.parse::<usize>() {
                    self.with_settings(|s| edit_header(&mut s.headers, row, column, text));
                }
            }
            _ => return false,
        }
        true
    }

    /// What the secret field of the auth shows.
    fn settings_secret(&self) -> String {
        let state = self.state.borrow();
        let Some(settings) = &state.settings else {
            return String::new();
        };
        let stored = settings.reference().and_then(|reference| {
            let key = state.books.get(&settings.root)?.key()?;
            let name = SecretName::Auth(reference.to_owned());
            let held = self.local.lock();
            held.secrets.value(&key, &name).map(str::to_owned)
        });
        stored.unwrap_or_else(|| edit::auth_fields(&settings.auth).1.to_owned())
    }

    /// `Open` of an inherited auth: the folder or collection it comes from.
    fn open_inherited(&self) {
        let found = {
            let state = self.state.borrow();
            let draft = &state.current().draft;
            let root = draft.collection.clone();
            let book = root.as_deref().and_then(|root| state.books.get(root));
            book.map(|book| {
                let folders = draft.path.as_ref().map(|path| book.folders_of(path));
                let from = folders
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .find(|folder| {
                        matches!(&folder.file, Some(Ok(file)) if file.model.auth != Auth::Inherit)
                    })
                    .map_or_else(RelPath::root, |folder| folder.path.clone());
                (book.root().to_owned(), from)
            })
        };
        if let Some((root, folder)) = found {
            self.open_settings(&root, folder);
        }
    }

    pub(super) fn sync_settings_view(&self, data: &HttpData<'_>, state: &State) {
        data.set_set_open(state.settings_open);
        let Some(settings) = state.settings.as_ref().filter(|_| state.settings_open) else {
            return;
        };
        let book = state.books.get(&settings.root);
        let collection = book.map_or_else(String::new, |book| text::name(book.name()));
        let folder = !settings.folder.is_root();
        let path = if folder {
            format!(
                "{collection} / {}",
                text::name(&settings.folder.to_string())
            )
        } else {
            collection
        };
        data.set_set_path(path.into());
        data.set_set_folder(folder);
        data.set_set_name(settings.name.as_str().into());
        data.set_set_unsaved(settings.unsaved());
        let headers = settings
            .headers
            .iter()
            .map(|row| table_row(row.enabled, &row.name, &row.value, false))
            .chain([table_row(true, "", "", true)])
            .collect::<Vec<_>>();
        super::sync::update(&self.models.set_headers, headers);
        let variables = settings
            .variables
            .rows
            .iter()
            .map(|row| EnvRow {
                name: row.name.as_str().into(),
                value: row.value.as_str().into(),
                secret: row.secret,
                revealed: row.revealed,
                no_value: row.secret && row.value.is_empty(),
                blank: false,
            })
            .chain([EnvRow {
                blank: true,
                secret: settings.variables.draft_secret,
                ..EnvRow::default()
            }])
            .collect::<Vec<_>>();
        super::sync::update(&self.models.set_variables, variables);
        self.sync_settings_auth(data, state, settings, folder);
    }

    /// The Auth controls are the request's; here they show the settings' auth.
    fn sync_settings_auth(
        &self,
        data: &HttpData<'_>,
        state: &State,
        settings: &Settings,
        folder: bool,
    ) {
        let kind = edit::auth_kind(&settings.auth).map_or(-1, |k| k as i32);
        // a collection has nothing to inherit from
        data.set_auth_kind(if folder || kind != 0 { kind } else { 1 });
        data.set_auth_no_inherit(!folder);
        let nested = !settings.folder.parent().is_root();
        let label = if nested {
            "Inherit from folder"
        } else {
            "Inherit from collection"
        };
        data.set_auth_inherit_label(label.into());
        data.set_auth_name(edit::auth_fields(&settings.auth).0.into());
        let stored = settings.reference().and_then(|reference| {
            let key = state.books.get(&settings.root)?.key()?;
            let held = self.local.lock();
            let name = SecretName::Auth(reference.to_owned());
            held.secrets.value(&key, &name).map(str::to_owned)
        });
        let secret = stored.unwrap_or_else(|| edit::auth_fields(&settings.auth).1.to_owned());
        data.set_auth_secret(SharedString::from(secret));
        data.set_auth_revealed(settings.revealed);
        let query = matches!(
            settings.auth,
            Auth::ApiKey {
                placement: ApiKeyPlacement::Query,
                ..
            }
        );
        data.set_auth_placement(i32::from(query));
        data.set_auth_note(SharedString::new());
        self.sync_auth_settings(data, state, settings);
        data.set_inherit_open(false);
        data.set_inherit_secret(false);
    }
}

fn table_row(checked: bool, name: &str, value: &str, blank: bool) -> TableRow {
    TableRow {
        checked,
        name: name.into(),
        value: value.into(),
        blank,
        marks: ModelRc::new(VecModel::default()),
        ..TableRow::default()
    }
}

fn edit_header(rows: &mut Vec<Row>, at: usize, column: &str, text: &str) {
    if at >= rows.len() {
        if text.is_empty() {
            return;
        }
        rows.push(Row {
            name: String::new(),
            value: String::new(),
            enabled: true,
        });
    }
    let Some(row) = rows.get_mut(at) else { return };
    match column {
        "name" => text.clone_into(&mut row.name),
        _ => text.clone_into(&mut row.value),
    }
}
