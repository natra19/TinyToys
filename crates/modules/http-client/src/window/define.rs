//! The card of a variable, and defining one that is missing.

use super::Inner;
use super::asking::{Form, FormKind, Place};
use super::books::Change;
use super::desktop::TimerKind;
use super::env_shared::FirstVariable;
use super::state::{Dialog, VarCard};
use crate::environments::editor::environment_id;
use crate::environments::{self};
use crate::request::prepare::Scope;
use crate::trust::text;
use std::time::Duration;
use tt_http::model::{Environment, Variable, VariableValue};
use tt_http::store::local::{SecretName, Source, is_shared};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{Expected, RelPath, StoreError};
use tt_http::vars::Origin;

const CARD_AFTER: Duration = Duration::from_millis(500);

fn environment_label(scope: &Scope, id: &str) -> String {
    let name = scope.names.get(id).map_or(id, String::as_str);
    format!("Environment: {}", text::name(name))
}

impl Inner {
    pub(super) fn url_of_tab(&self) -> String {
        self.state.borrow().current().draft.request.url.clone()
    }

    pub(super) fn card_later(&self) {
        let url = self.url_of_tab();
        let caret = self.state.borrow().caret;
        if environments::name_at(&url, Some(caret)).is_none() {
            self.services.desktop.disarm(TimerKind::Card);
            return;
        }
        let me = self.me.clone();
        self.services.desktop.arm(
            TimerKind::Card,
            CARD_AFTER,
            Box::new(move || {
                Self::run(&me, |window| {
                    let caret = window.state.borrow().caret;
                    let url = window.url_of_tab();
                    if let Some(name) = environments::name_at(&url, Some(caret)) {
                        window.open_card(Some(name.to_owned()));
                        window.sync();
                    }
                });
            }),
        );
    }

    /// The variable at the caret of the URL, else the first one of the request.
    pub(super) fn open_card(&self, name: Option<String>) -> bool {
        let name = name.or_else(|| {
            let url = self.url_of_tab();
            let caret = self.state.borrow().caret;
            environments::name_at(&url, Some(caret))
                .or_else(|| environments::name_at(&url, None))
                .map(str::to_owned)
        });
        let Some(name) = name else { return false };
        let card = environments::card(&self.scope(), &name);
        self.state.borrow_mut().variable = Some(VarCard {
            name: card.name,
            lines: card.lines,
            value: card.value,
            secret: card.secret,
            editable: card.editable,
        });
        true
    }

    /// The names the active request has no value for.
    pub(crate) fn missing_names(&self, scope: &Scope) -> Vec<String> {
        let state = self.state.borrow();
        let request = &state.current().draft.request;
        if request.url.trim().is_empty() {
            return Vec::new();
        }
        crate::request::prepare::glanced(request, scope)
            .map(|wire| wire.missing)
            .unwrap_or_default()
    }

    pub(crate) fn open_define(&self, name: Option<String>) -> bool {
        let scope = self.scope();
        let Some(name) = name.or_else(|| self.missing_names(&scope).into_iter().next()) else {
            return false;
        };
        if name.starts_with('$') {
            return false;
        }
        let mut choices = Vec::new();
        let active = self.active_id(self.tab_root().as_deref());
        // a shared environment takes values from a request of anywhere
        if let Some(id) = active.as_deref().filter(|id| is_shared(id)) {
            choices.push((
                environment_label(&scope, id),
                Place::Variable(Origin::Environment(id.to_owned())),
            ));
        }
        {
            let state = self.state.borrow();
            let draft = &state.current().draft;
            let book = draft.collection.as_ref().and_then(|r| state.books.get(r));
            if let Some(book) = book {
                if let Some(node) = book.environment_node() {
                    choices.push((
                        format!("Environment: {}", text::name(&node.name)),
                        Place::Variable(Origin::Environment(node.path.to_string())),
                    ));
                }
                let folders = draft.path.as_ref().map(|p| book.folders_of(p));
                for folder in folders.unwrap_or_default().iter().rev() {
                    if folder.file.as_ref().is_some_and(Result::is_ok) {
                        choices.push((
                            format!("Folder: {}", text::name(&folder.name)),
                            Place::Variable(Origin::Folder(folder.path.to_string())),
                        ));
                    }
                }
                choices.push((
                    format!("Collection: {}", text::name(book.name())),
                    Place::Variable(Origin::Collection(String::new())),
                ));
            }
        }
        choices.push(("Globals".to_owned(), Place::Variable(Origin::Globals)));
        if active.is_none() {
            choices.push(("New environment…".to_owned(), Place::NewEnvironment));
        }
        let mut form = Form::new(FormKind::Define { name }, "Define a variable", "Define");
        form.field = Some("Value");
        form.check = Some(("Secret", false));
        form.choices = choices;
        self.ask(Dialog::Form(form))
    }

    pub(crate) fn submit_define(&self, name: &str, form: &Form) {
        let value = form.value.clone();
        let secret = form.check.is_some_and(|(_, checked)| checked);
        let place = match form.choices.get(form.chosen) {
            Some((_, Place::Variable(place))) => place,
            Some((_, Place::NewEnvironment)) => {
                let name = name.to_owned();
                self.open_new_environment(Some(FirstVariable {
                    name,
                    value,
                    secret,
                }));
                return;
            }
            _ => return,
        };
        if let Origin::Environment(id) = place
            && is_shared(id)
        {
            let variable = Variable {
                name: name.to_owned(),
                value: if secret {
                    VariableValue::Secret
                } else {
                    VariableValue::Plain(value.clone())
                },
            };
            self.define_shared(id, &variable, &value);
            return;
        }
        if *place == Origin::Globals {
            self.local.lock().secrets.set(
                &CollectionKey::globals(),
                SecretName::Global(name.to_owned()),
                &value,
                secret,
                Source::Typed,
            );
            self.save_local();
            return;
        }
        let Some(root) = self.state.borrow().current().draft.collection.clone() else {
            return;
        };
        let (file, stored) = match place {
            Origin::Environment(path) => (
                RelPath::parse(path),
                RelPath::parse(path).map(|p| SecretName::EnvironmentVariable {
                    environment: environment_id(&p),
                    name: name.to_owned(),
                }),
            ),
            Origin::Folder(folder) => (
                RelPath::parse(folder).and_then(|p| p.join("folder.toml")),
                Some(SecretName::FolderVariable {
                    folder: folder.clone(),
                    name: name.to_owned(),
                }),
            ),
            _ => (
                RelPath::parse("collection.toml"),
                Some(SecretName::CollectionVariable(name.to_owned())),
            ),
        };
        let (Some(file), Some(stored)) = (file, stored) else {
            return;
        };
        if secret {
            let Some(key) = self.key_of(&root) else {
                self.services
                    .context
                    .show_notice("This collection has no id, so it can't keep secrets.");
                return;
            };
            self.local
                .lock()
                .secrets
                .set(&key, stored, &value, true, Source::Typed);
            self.save_local();
        }
        let variable = Variable {
            name: name.to_owned(),
            value: if secret {
                VariableValue::Secret
            } else {
                VariableValue::Plain(value)
            },
        };
        let place = place.clone();
        self.operate(&root, move |dir, _| {
            define_in(dir, &file, &place, variable).map(|()| Change::Nothing)
        });
    }
}

fn put(variables: &mut Vec<Variable>, new: Variable) {
    match variables.iter_mut().find(|v| v.name == new.name) {
        Some(found) => *found = new,
        None => variables.push(new),
    }
}

fn define_in(
    dir: &tt_http::store::CollectionDir,
    file: &RelPath,
    place: &Origin,
    variable: Variable,
) -> Result<(), StoreError> {
    macro_rules! add {
        ($model:ty) => {{
            let read = dir.read::<$model>(file)?;
            let mut model = read.model;
            put(&mut model.variables, variable);
            dir.save(file, &model, Expected::Unchanged(read.stamp))
                .map(drop)
        }};
    }
    match place {
        Origin::Environment(_) => add!(Environment),
        Origin::Folder(_) => add!(tt_http::model::Folder),
        _ => add!(tt_http::model::Collection),
    }
}
