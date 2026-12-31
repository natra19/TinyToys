//! The table of one environment, or of `Globals`, while it is edited. Saving writes the file
//! without any secret value; those go to the local store.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tt_http::model::{Environment, FORMAT, Variable, VariableValue};
use tt_http::store::local::{SecretName, Secrets, Source};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{RelPath, Stamp};

#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct Row {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) secret: bool,
    /// Typed in this window.
    pub(crate) typed: bool,
    pub(crate) revealed: bool,
    /// The secret value set aside while `Secret` is off: turning it on again brings it back.
    pub(crate) held: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Which {
    File(RelPath),
    /// The variables of a folder; the root path stands for the collection.
    Folder(RelPath),
    /// A shared environment, by its id.
    Shared(String),
    Globals,
}

#[derive(Clone)]
pub(crate) struct Editor {
    /// The collection of the file, whatever tab is active when it is saved; `None` for
    /// `Globals`.
    pub(crate) root: Option<PathBuf>,
    pub(crate) which: Which,
    pub(crate) title: String,
    pub(crate) rows: Vec<Row>,
    /// The names the store had values for when it was read.
    pub(crate) stored: Vec<String>,
    /// Of the file as it was read or written last; shared with the writes on their way, so
    /// that one starts from what the one before it left.
    pub(crate) stamp: Option<Arc<Mutex<Stamp>>>,
    pub(crate) unsaved: bool,
    /// `Secret` chosen on the empty row, before there is a variable.
    pub(crate) draft_secret: bool,
}

pub(crate) fn environment_id(rel: &RelPath) -> String {
    crate::collections::stem(rel.name()).to_owned()
}

fn secret_name(which: &Which, name: &str) -> SecretName {
    match which {
        Which::File(rel) => SecretName::EnvironmentVariable {
            environment: environment_id(rel),
            name: name.to_owned(),
        },
        Which::Folder(folder) if folder.is_root() => {
            SecretName::CollectionVariable(name.to_owned())
        }
        Which::Folder(folder) => SecretName::FolderVariable {
            folder: folder.to_string(),
            name: name.to_owned(),
        },
        Which::Globals => SecretName::Global(name.to_owned()),
        Which::Shared(id) => SecretName::EnvironmentVariable {
            environment: id.clone(),
            name: name.to_owned(),
        },
    }
}

impl Editor {
    pub(crate) fn of_file(
        root: PathBuf,
        rel: RelPath,
        model: &Environment,
        stamp: Stamp,
        key: Option<&CollectionKey>,
        secrets: &Secrets,
    ) -> Self {
        let mut editor = Self::of_variables(
            root,
            Which::File(rel),
            model.name.clone(),
            &model.variables,
            key,
            secrets,
        );
        editor.stamp = Some(Arc::new(Mutex::new(stamp)));
        editor
    }

    pub(crate) fn of_variables(
        root: PathBuf,
        which: Which,
        title: String,
        variables: &[Variable],
        key: Option<&CollectionKey>,
        secrets: &Secrets,
    ) -> Self {
        let mut stored = Vec::new();
        let rows = variables
            .iter()
            .map(|variable| {
                let (value, secret) = match &variable.value {
                    VariableValue::Plain(value) => (value.clone(), false),
                    VariableValue::Secret => {
                        let held = key.and_then(|key| {
                            secrets.value(key, &secret_name(&which, &variable.name))
                        });
                        if held.is_some() {
                            stored.push(variable.name.clone());
                        }
                        (held.unwrap_or_default().to_owned(), true)
                    }
                };
                Row {
                    name: variable.name.clone(),
                    value,
                    secret,
                    ..Row::default()
                }
            })
            .collect();
        Self {
            root: Some(root),
            which,
            title,
            rows,
            stored,
            stamp: None,
            unsaved: false,
            draft_secret: false,
        }
    }

    pub(crate) fn of_globals(secrets: &Secrets) -> Self {
        let key = CollectionKey::globals();
        let mut rows = Vec::new();
        let mut stored = Vec::new();
        for name in secrets.names(&key) {
            if let SecretName::Global(variable) = name {
                stored.push(variable.clone());
                rows.push(Row {
                    name: variable.clone(),
                    value: secrets.value(&key, name).unwrap_or_default().to_owned(),
                    secret: secrets.is_hidden(&key, name),
                    ..Row::default()
                });
            }
        }
        Self {
            root: None,
            which: Which::Globals,
            title: "Globals".to_owned(),
            rows,
            stored,
            stamp: None,
            unsaved: false,
            draft_secret: false,
        }
    }

    /// `None` once it is deleted.
    pub(crate) fn of_shared(id: &str, secrets: &Secrets) -> Option<Self> {
        let shared = secrets.shared_environment(id)?;
        let mut stored = Vec::new();
        let rows = shared
            .variables
            .iter()
            .map(|variable| {
                let held = secrets.shared_value(id, &variable.name);
                if held.is_some() {
                    stored.push(variable.name.clone());
                }
                Row {
                    name: variable.name.clone(),
                    value: held.map_or_else(String::new, |(value, _)| value.to_owned()),
                    secret: variable.secret,
                    ..Row::default()
                }
            })
            .collect();
        Some(Self {
            root: None,
            which: Which::Shared(id.to_owned()),
            title: shared.name.clone(),
            rows,
            stored,
            stamp: None,
            unsaved: false,
            draft_secret: false,
        })
    }

    /// Whether it is kept on this PC only, not in a collection's file.
    pub(crate) fn is_local(&self) -> bool {
        matches!(self.which, Which::Globals | Which::Shared(_))
    }

    /// An index past the end adds a row.
    pub(crate) fn edit(&mut self, index: usize, name: Option<&str>, value: Option<&str>) {
        if index >= self.rows.len() {
            if name.or(value).is_none_or(str::is_empty) {
                return;
            }
            self.rows.push(Row {
                secret: std::mem::take(&mut self.draft_secret),
                ..Row::default()
            });
        }
        let Some(row) = self.rows.get_mut(index) else {
            return;
        };
        if let Some(name) = name
            && row.name != name
        {
            name.clone_into(&mut row.name);
            self.unsaved = true;
        }
        if let Some(value) = value
            && row.value != value
        {
            value.clone_into(&mut row.value);
            row.typed = true;
            self.unsaved = true;
        }
    }

    pub(crate) fn toggle_secret(&mut self, index: usize) {
        if let Some(row) = self.rows.get_mut(index) {
            row.secret = !row.secret;
            // a secret never becomes text of the file by a click: it is typed again
            if !row.secret {
                row.held = Some(std::mem::take(&mut row.value)).filter(|held| !held.is_empty());
                row.typed = false;
            } else if row.value.is_empty()
                && let Some(held) = row.held.take()
            {
                row.value = held;
            }
            row.revealed = false;
            self.unsaved = true;
        } else {
            self.draft_secret ^= true;
        }
    }

    pub(crate) fn remove(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
            self.unsaved = true;
        }
    }

    /// The file without secret values.
    pub(crate) fn model(&self) -> Environment {
        Environment {
            format: FORMAT,
            name: self.title.clone(),
            variables: self
                .rows
                .iter()
                .filter(|row| !row.name.trim().is_empty())
                .map(|row| Variable {
                    name: row.name.trim().to_owned(),
                    value: if row.secret {
                        VariableValue::Secret
                    } else {
                        VariableValue::Plain(row.value.clone())
                    },
                })
                .collect(),
        }
    }

    /// The names the store holds values for once these rows are kept.
    pub(crate) fn stored_after(&self) -> Vec<String> {
        let global = self.is_local();
        self.rows
            .iter()
            .filter(|row| global || (row.secret && !row.value.is_empty()))
            .map(|row| row.name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// Writes the values the local store holds: the secret ones of a file, all of `Globals`.
    pub(crate) fn keep(&self, secrets: &mut Secrets, key: &CollectionKey) {
        if let Which::Shared(id) = &self.which {
            self.keep_shared(secrets, id);
            return;
        }
        let global = self.which == Which::Globals;
        let kept: Vec<&Row> = self
            .rows
            .iter()
            .filter(|row| !row.name.trim().is_empty())
            .filter(|row| global || (row.secret && !row.value.is_empty()))
            .collect();
        // renamed, removed or no longer secret
        for name in &self.stored {
            if !kept.iter().any(|row| row.name.trim() == name) {
                secrets.remove(key, &secret_name(&self.which, name));
            }
        }
        for row in kept {
            let source = if row.typed {
                Source::Typed
            } else {
                Source::Other
            };
            let name = secret_name(&self.which, row.name.trim());
            secrets.set(key, name, &row.value, row.secret, source);
        }
    }

    fn keep_shared(&self, secrets: &mut Secrets, id: &str) {
        let mut names = Vec::new();
        for row in &self.rows {
            let name = row.name.trim();
            if name.is_empty() {
                continue;
            }
            let source = if row.typed {
                Source::Typed
            } else {
                Source::Other
            };
            secrets.set_shared_variable(id, name, &row.value, row.secret, source);
            names.push(name);
        }
        secrets.keep_shared_variables(id, &names);
    }
}
