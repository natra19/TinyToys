//! Pushes the environment picker, the environments view and the offered variables into the
//! window.

use std::rc::Rc;

use slint::{ModelRc, SharedString, VecModel};

use super::Inner;
use super::state::State;
use super::sync::update;
use crate::collections::stem;
use crate::environments::complete::Entry;
use crate::environments::editor::{Editor, Which};
use crate::trust::text;
use crate::ui::{CompletionRow, EnvItem, EnvOption, EnvRow, HttpData};

const WHAT_FOR: &str = "Keep values such as {{base_url}} and switch them at once.";
const HEADING: i32 = 0;
const CHOICE: i32 = 1;
const NOTE: i32 = 2;
const LINE: i32 = 3;
const ACTION: i32 = 4;

fn option(kind: i32, label: &str, id: i32) -> EnvOption {
    EnvOption {
        kind,
        label: label.into(),
        id,
        checked: false,
    }
}

impl Inner {
    /// The picker: the collection's environments, the shared ones, `None` and the actions.
    pub(super) fn sync_picker(&self, data: &HttpData<'_>) {
        let root = self.tab_root();
        let active = self.active_id(root.as_deref());
        let files: Vec<(String, String)> = {
            let state = self.state.borrow();
            let book = root.as_deref().and_then(|root| state.books.get(root));
            let files = book.map_or(&[][..], |book| &book.tree.environments[..]);
            files
                .iter()
                .map(|e| (stem(e.path.name()).to_owned(), text::name(&e.name)))
                .collect()
        };
        let shared: Vec<(String, String)> = self
            .local
            .lock()
            .secrets
            .shared_environments()
            .iter()
            .map(|e| (e.id.clone(), text::name(&e.name)))
            .collect();

        let mut options = Vec::new();
        let (mut current, mut checked, mut at) = (None, -1, 0);
        for (heading, group) in [("This collection", &files), ("All collections", &shared)] {
            if !group.is_empty() {
                options.push(option(HEADING, heading, 0));
            }
            for (id, name) in group {
                let mut row = option(CHOICE, name, at);
                row.checked = active.as_ref() == Some(id);
                if row.checked {
                    checked = options.len() as i32;
                    current = Some(name.clone());
                }
                options.push(row);
                at += 1;
            }
        }
        if at == 0 {
            options.push(option(NOTE, WHAT_FOR, 0));
        } else {
            let mut none = option(CHOICE, "None", at);
            none.checked = current.is_none();
            if none.checked {
                checked = options.len() as i32;
            }
            options.push(none);
        }
        options.push(option(LINE, "", 0));
        options.push(option(ACTION, "New environment…", -2));
        options.push(option(ACTION, "Manage environments…", -3));

        data.set_env_chosen(current.is_some());
        data.set_env_current(current.unwrap_or_else(|| "None".to_owned()).into());
        data.set_env_option_checked(checked);
        data.set_env_options(ModelRc::new(VecModel::from(options)));
    }

    /// The environments view: the list on the left and the shown one on the right.
    pub(super) fn sync_environments(&self, data: &HttpData<'_>, state: &State) {
        data.set_env_view(state.env_open);
        let Some(editor) = state.env.as_ref().filter(|_| state.env_open) else {
            data.set_env_actions_open(false);
            return;
        };
        let draft = &state.current().draft;
        let tab_root = draft
            .collection
            .as_deref()
            .filter(|root| state.books.get(root).is_some());
        let book = state.books.context(state.env_root.as_deref());
        let files = book.map_or(&[][..], |book| &book.tree.environments[..]);
        let in_book = book.and_then(|book| book.environment.as_deref());
        let here = self.active_id(tab_root);
        let held = self.local.lock();
        let shared = held.secrets.shared_environments();
        let book_name = book.map_or_else(String::new, |b| text::name(b.name()));

        let mut list = Vec::new();
        let header = |label: &str| EnvItem {
            header: true,
            label: label.into(),
            ..EnvItem::default()
        };
        let item = |label: &str, at: usize, selected: bool, active: bool| EnvItem {
            label: label.into(),
            index: at as i32,
            selected,
            active,
            ..EnvItem::default()
        };
        if let Some(book) = book.filter(|_| !files.is_empty()) {
            // a request that is not saved yet is in none: the collection is named
            list.push(header(if tab_root == Some(book.root()) {
                "This collection"
            } else {
                &book_name
            }));
        }
        let (mut title, mut place) = (String::new(), String::new());
        let mut active = false;
        for (at, node) in files.iter().enumerate() {
            let name = text::name(&node.name);
            let shown = editor.which == Which::File(node.path.clone());
            let on = in_book == Some(stem(node.path.name()));
            if shown {
                (title, place, active) = (name.clone(), format!("Only in {book_name}"), on);
            }
            list.push(item(&name, at, shown, on));
        }
        list.push(header("All collections"));
        for (at, environment) in shared.iter().enumerate() {
            let name = text::name(&environment.name);
            let shown = editor.which == Which::Shared(environment.id.clone());
            let on = here.as_deref() == Some(&environment.id);
            if shown {
                let usable = "Usable in every collection and by requests not saved yet";
                (title, place, active) = (name.clone(), usable.to_owned(), on);
            }
            list.push(item(&name, files.len() + at, shown, on));
        }
        let globals = editor.which == Which::Globals;
        let at = files.len() + shared.len();
        let mut row = item("Globals", at, globals, false);
        row.note = "Always available".into();
        list.push(row);
        if globals {
            title = "Globals".to_owned();
            place = "Used in every collection and by requests not saved yet".to_owned();
        }

        data.set_env_list(ModelRc::new(VecModel::from(list)));
        data.set_env_title(title.into());
        data.set_env_where(place.into());
        data.set_env_is_active(active && !globals);
        data.set_env_can_use(!active && !globals);
        data.set_env_none(files.is_empty() && shared.is_empty());
        data.set_env_globals(globals);
        data.set_env_example(example(editor).into());
        data.set_env_state(match (editor.unsaved, state.env_failed) {
            (true, true) => "Not saved".into(),
            (true, false) => SharedString::new(),
            (false, _) => "Saved".into(),
        });
        drop(held);
        let mut rows: Vec<EnvRow> = editor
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
            .collect();
        rows.push(EnvRow {
            blank: true,
            secret: editor.draft_secret,
            ..EnvRow::default()
        });
        update(&self.models.env, rows);
    }

    pub(super) fn sync_completion(&self, data: &HttpData<'_>, state: &State) {
        let Some(open) = &state.completion else {
            data.set_comp_key(SharedString::new());
            return;
        };
        let rows: Vec<CompletionRow> = open
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Variable { name, value, from } => CompletionRow {
                    name: name.into(),
                    value: value.into(),
                    from: from.into(),
                    create: false,
                },
                Entry::Create(name) => CompletionRow {
                    name: format!("Create variable “{name}”").into(),
                    create: true,
                    ..CompletionRow::default()
                },
            })
            .collect();
        data.set_comp_items(ModelRc::from(Rc::new(VecModel::from(rows))));
        data.set_comp_at(open.at as i32);
        data.set_comp_key(open.key.as_str().into());
    }
}

/// How a variable is used, with the first name of the table that is not a secret; never a value.
fn example(editor: &Editor) -> String {
    let named = (editor.rows.iter())
        .filter(|row| !row.secret)
        .map(|row| row.name.trim())
        .find(|name| !name.is_empty());
    let name = named.unwrap_or("base_url");
    let lower = name.to_ascii_lowercase();
    let address = ["url", "host", "base", "address"]
        .iter()
        .any(|part| lower.contains(part));
    let (used, changes) = if address {
        (format!("{{{{{name}}}}}/v1/books in the URL"), "address")
    } else {
        (format!("{{{{{name}}}}} in a request"), "value")
    };
    if editor.which == Which::Globals {
        format!("Type {used}. Globals are used whatever environment is chosen.")
    } else {
        format!("Type {used}. Switch environments to change the {changes}.")
    }
}
