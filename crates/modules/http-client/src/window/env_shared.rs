//! Making, renaming, duplicating and deleting environments: shared ones on this PC, a
//! collection's own as its files.

use std::path::{Path, PathBuf};

use tt_http::model::{Environment, FORMAT, Variable, VariableValue};
use tt_http::store::RelPath;
use tt_http::store::local::SHARED_PREFIX;

use super::Inner;
use super::asking::{Ask, Form, FormKind, Place, Question};
use super::books::Change;
use super::state::Dialog;
use crate::adapters;
use crate::collections::{Target, stem};
use crate::environments::editor::Which;
use crate::trust::text;

pub(super) const NAME_TAKEN: &str = "An environment with this name already exists.";

/// A variable the new environment starts with, from `Define`.
#[derive(Clone)]
pub(crate) struct FirstVariable {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) secret: bool,
}

fn new_id() -> String {
    format!(
        "{SHARED_PREFIX}{:016x}",
        u64::from_le_bytes(adapters::random())
    )
}

impl Inner {
    /// `New environment…`: its name and, for a request of a collection, where it is used.
    pub(super) fn open_new_environment(&self, first: Option<FirstVariable>) -> bool {
        // nothing is written over the local files before they were read
        if !self.state.borrow().loaded {
            return true;
        }
        let root = self.tab_root();
        let choices = if root.is_some() {
            vec![
                ("This collection".to_owned(), Place::ThisCollection),
                ("All collections".to_owned(), Place::AllCollections),
            ]
        } else {
            Vec::new()
        };
        let mut form = Form::new(
            FormKind::NewEnvironment { root, first },
            "New environment",
            "Create",
        );
        form.field = Some("Name");
        if choices.is_empty() {
            "Usable in every collection and by requests not saved yet.".clone_into(&mut form.note);
        } else {
            form.choices_label = "Use in";
            form.choices = choices;
        }
        self.ask(Dialog::Form(form))
    }

    fn shared_name_taken(&self, name: &str, but: Option<&str>) -> bool {
        let wanted = name.to_lowercase();
        self.local
            .lock()
            .secrets
            .shared_environments()
            .iter()
            .any(|e| Some(e.id.as_str()) != but && e.name.to_lowercase() == wanted)
    }

    /// The dialog's `Create`; `Err` says why not.
    pub(super) fn create_environment(
        &self,
        root: Option<&Path>,
        form: &Form,
        first: Option<FirstVariable>,
    ) -> Result<(), &'static str> {
        let name = form.value.trim().to_owned();
        if name.is_empty() {
            return Err("Enter a name.");
        }
        let here = matches!(
            form.choices.get(form.chosen),
            Some((_, Place::ThisCollection))
        );
        match root.filter(|_| here) {
            Some(root) => {
                let environment = Environment {
                    format: FORMAT,
                    name,
                    variables: Vec::new(),
                };
                self.state.borrow_mut().first_variable = first;
                self.operate(root, move |dir, data| {
                    dir.create_environment(&environment, data)
                        .map(|made| Change::Environment(made.path))
                });
            }
            None => {
                if self.shared_name_taken(&name, None) {
                    return Err(NAME_TAKEN);
                }
                let id = new_id();
                self.flush_environment();
                self.local.lock().secrets.add_shared(&id, &name);
                self.save_local();
                self.set_active(self.tab_root().as_deref(), Some(id.clone()));
                self.environment_made(Which::Shared(id), None, first);
            }
        }
        Ok(())
    }

    /// The file of a new environment of the collection at `root` is there.
    pub(super) fn environment_created(&self, root: &Path, path: RelPath) {
        let first = self.state.borrow_mut().first_variable.take();
        self.set_active(Some(root), Some(stem(path.name()).to_owned()));
        self.environment_made(Which::File(path), Some(root.to_owned()), first);
    }

    /// The new one is shown, with the caret in its empty first row.
    fn environment_made(&self, which: Which, root: Option<PathBuf>, first: Option<FirstVariable>) {
        self.open_environments(Some(which), root);
        match first {
            Some(first) => {
                self.with_editor(|e| {
                    e.edit(0, Some(&first.name), None);
                    if first.secret {
                        e.toggle_secret(0);
                    }
                    e.edit(0, None, Some(&first.value));
                });
                self.save_environment(None);
            }
            None => {
                let data = slint::ComponentHandle::global::<crate::ui::HttpData<'_>>(&self.ui);
                data.set_env_focus(true);
            }
        }
    }

    /// Rename, Duplicate and Delete of the shown environment.
    pub(super) fn environment_command(&self, name: &str) {
        self.flush_environment();
        let Some((which, title, root)) = self
            .state
            .borrow()
            .env
            .as_ref()
            .map(|e| (e.which.clone(), e.title.clone(), e.root.clone()))
        else {
            return;
        };
        match which {
            Which::Shared(id) => self.shared_command(name, id, title),
            Which::File(rel) => {
                let Some(root) = root else { return };
                let target = Target::Request(root, rel);
                match name {
                    "env-delete" => {
                        self.ask_delete(&target, false);
                    }
                    "env-duplicate" => self.tree_command(&target, "duplicate"),
                    _ => {
                        let mut form = Form::new(FormKind::Rename(target), "Rename", "Rename");
                        form.field = Some("Name");
                        form.value = title;
                        self.ask(Dialog::Form(form));
                    }
                }
            }
            Which::Folder(_) | Which::Globals => {}
        }
    }

    fn shared_command(&self, name: &str, id: String, title: String) {
        match name {
            "env-delete" => self.put_question(Question {
                title: format!("Delete “{}”?", text::name(&title)),
                rows: Vec::new(),
                text: "Its variables, secret values and cookies are removed from this PC. It \
                       can't be brought back."
                    .to_owned(),
                buttons: vec![("delete", "Delete"), ("cancel", "Cancel")],
                ask: Ask::DeleteShared(id),
            }),
            "env-duplicate" => {
                let mut copy = format!("{title} copy");
                let mut number = 1;
                while self.shared_name_taken(&copy, None) {
                    number += 1;
                    copy = format!("{title} copy {number}");
                }
                let new = new_id();
                self.local.lock().secrets.duplicate_shared(&id, &new, &copy);
                self.save_local();
                self.show_environment(&Which::Shared(new), None);
            }
            _ => {
                let mut form = Form::new(FormKind::RenameShared(id), "Rename", "Rename");
                form.field = Some("Name");
                form.value = title;
                self.ask(Dialog::Form(form));
            }
        }
    }

    /// Its id stays, so its values, cookies and captures need no moving.
    pub(super) fn rename_shared(&self, id: &str, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name.");
        }
        if self.shared_name_taken(name, Some(id)) {
            return Err(NAME_TAKEN);
        }
        self.local.lock().secrets.rename_shared(id, name);
        self.save_local();
        self.with_editor(|e| {
            if e.which == Which::Shared(id.to_owned()) {
                name.clone_into(&mut e.title);
            }
        });
        Ok(())
    }

    pub(super) fn delete_shared(&self, id: &str) {
        self.local.lock().shared_gone(id);
        // whoever had chosen it has none now
        let chosen_by: Vec<PathBuf> = self
            .state
            .borrow()
            .books
            .list
            .iter()
            .filter(|book| book.environment.as_deref() == Some(id))
            .map(|book| book.root().to_owned())
            .collect();
        for root in chosen_by {
            self.set_active(Some(&root), None);
        }
        if self.local.lock().state.unsaved_environment.as_deref() == Some(id) {
            self.set_active(None, None);
        }
        for tab in &mut self.state.borrow_mut().tabs {
            if tab.holder.as_ref().is_some_and(|(_, of)| of == id) {
                tab.holder = None;
            }
        }
        self.save_local();
        self.save_cookies();
        let shown = self.state.borrow().env.as_ref().map(|e| e.which.clone());
        if shown == Some(Which::Shared(id.to_owned())) {
            self.show_environment(&Which::Globals, None);
        }
    }

    /// The value `Define` puts into the shared environment `id`.
    pub(super) fn define_shared(&self, id: &str, variable: &Variable, value: &str) {
        let secret = variable.value == VariableValue::Secret;
        self.local.lock().secrets.set_shared_variable(
            id,
            &variable.name,
            value,
            secret,
            tt_http::store::local::Source::Typed,
        );
        self.save_local();
    }
}
