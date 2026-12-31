//! Pushes the tree, the environments, the variable marks and the questions into the window.

use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};
use tt_http::assemble::effective_auth;
use tt_http::model::{Auth, Folder};

use super::Inner;
use super::state::{Dialog, State};
use super::sync::{strings, update};
use super::tree_actions::menu_items;
use crate::collections::tree;
use crate::environments::marks;
use crate::request::edit;
use crate::request::prepare::Scope;
use crate::trust::text;
use crate::ui::{HttpData, MenuItem, QuestionButton, QuestionRow, TreeItem, VarMark};

pub(crate) fn var_marks(value: &str, scope: &Scope) -> ModelRc<VarMark> {
    let marks: Vec<VarMark> = marks(value, scope)
        .into_iter()
        .map(|mark| VarMark {
            prefix: mark.prefix.into(),
            text: mark.text.into(),
            missing: mark.missing,
        })
        .collect();
    ModelRc::new(VecModel::from(marks))
}

/// Whether the model already holds these marks, so that rows stay as they are.
pub(crate) fn same_marks(a: &ModelRc<VarMark>, b: &ModelRc<VarMark>) -> bool {
    a.row_count() == b.row_count() && a.iter().zip(b.iter()).all(|(a, b)| a == b)
}

fn auth_name(auth: &Auth) -> &'static str {
    match auth {
        Auth::Basic { .. } => "Basic",
        Auth::Bearer { .. } => "Bearer token",
        Auth::ApiKey { .. } => "API key",
        Auth::OAuth2(_) => "OAuth 2",
        Auth::Digest { .. } => "Digest",
        Auth::Aws { .. } => "AWS signature",
        Auth::ClientCert => "Client certificate",
        Auth::Inherit | Auth::None => "no auth",
    }
}

/// The note of an inheriting request, and the key of an inherited stored secret.
pub(crate) fn inherited_auth<'a>(
    scope: &'a Scope,
    request: &tt_http::model::Request,
) -> (String, Option<&'a str>) {
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    let (auth, level) = effective_auth(request, &folders, scope.collection.as_ref());
    let Some(level) = level else {
        let note = if scope.root.is_some() {
            "Nothing to inherit: no auth is set above this request."
        } else {
            "No collection: nothing is inherited."
        };
        return (note.to_owned(), None);
    };
    let from_folder = folders.iter().any(|folder| folder.name == level);
    let kind = if from_folder { "folder" } else { "collection" };
    let reference = match auth {
        Auth::Basic { password: s, .. }
        | Auth::Bearer { token: s }
        | Auth::ApiKey { value: s, .. }
        | Auth::Digest { password: s, .. } => match s {
            tt_http::model::SecretValue::Stored(key) => Some(key.clone()),
            tt_http::model::SecretValue::Template(_) => None,
        },
        Auth::OAuth2(oauth) => match &oauth.client_secret {
            tt_http::model::SecretValue::Stored(key) => Some(key.clone()),
            tt_http::model::SecretValue::Template(_) => None,
        },
        _ => None,
    };
    // borrow the key from the scope's own copy of the file
    let reference = reference.and_then(|wanted| {
        scope
            .collection
            .iter()
            .map(|c| &c.auth)
            .chain(scope.folders.iter().map(|f| &f.auth))
            .filter_map(edit::inherited_reference)
            .find(|key| *key == wanted)
    });
    let note = format!(
        "Uses {} from the {kind} {}.",
        auth_name(auth),
        text::name(level)
    );
    (note, reference)
}

impl Inner {
    pub(crate) fn sync_collections(&self, data: &HttpData<'_>, state: &State, scope: &Scope) {
        self.sync_tree(data, state);
        self.sync_variables(data, state, scope);
        self.sync_settings_view(data, state);
        self.sync_drag(data, state);
        self.sync_overlay(data, state);
    }

    fn sync_tree(&self, data: &HttpData<'_>, state: &State) {
        let (rows, matches) = tree::rows(&state.books);
        let unsaved = |target: &crate::collections::Target| {
            let crate::collections::Target::Request(root, path) = target else {
                return false;
            };
            state.tabs.iter().any(|tab| {
                tab.draft.unsaved
                    && tab.draft.collection.as_ref() == Some(root)
                    && tab.draft.path.as_ref() == Some(path)
            })
        };
        data.set_no_collections(state.books.list.is_empty() && state.books.missing.is_empty());
        update(
            &self.models.tree,
            rows.iter()
                .map(|row| TreeItem {
                    depth: row.depth,
                    kind: row.kind,
                    name: text::name(&row.name).into(),
                    method: text::shown(&row.method, 10).into(),
                    expanded: row.expanded,
                    warning: row.warning,
                    unsaved: unsaved(&row.target),
                    selected: state.books.selected.as_ref() == Some(&row.target),
                })
                .collect(),
        );
        let selected = rows
            .iter()
            .position(|row| state.books.selected.as_ref() == Some(&row.target));
        data.set_tree_selected(selected.map_or(0, |at| at as i32));
        data.set_search(state.books.query.as_str().into());
        let summary = match (state.books.query.trim().is_empty(), matches) {
            (true, _) => String::new(),
            (false, 1) => "1 match in names and URLs".to_owned(),
            (false, n) => format!("{n} matches in names and URLs"),
        };
        data.set_search_summary(summary.into());
        data.set_tree_note(tree::notes(&state.books).into());
        let items: Vec<MenuItem> = state.menu.as_ref().map_or_else(Vec::new, |menu| {
            menu_items(menu)
                .into_iter()
                .enumerate()
                .map(|(at, (_, label))| MenuItem {
                    id: at.to_string().into(),
                    label: label.into(),
                    enabled: true,
                    ..MenuItem::default()
                })
                .collect()
        });
        data.set_menu_items(ModelRc::new(VecModel::from(items)));
    }

    fn sync_variables(&self, data: &HttpData<'_>, state: &State, scope: &Scope) {
        let url = &state.current().draft.request.url;
        let marks = var_marks(url, scope);
        if !same_marks(&data.get_url_marks(), &marks) {
            data.set_url_marks(marks);
        }
    }

    fn sync_overlay(&self, data: &HttpData<'_>, state: &State) {
        let card = state.variable.as_ref();
        data.set_var_name(card.map_or_else(String::new, |c| c.name.clone()).into());
        data.set_var_lines(strings(
            card.into_iter().flat_map(|c| c.lines.iter().cloned()),
        ));
        data.set_var_can_copy(card.is_some_and(|c| c.value.is_some()));
        data.set_var_can_edit(card.is_some_and(|c| c.editable.is_some()));
        match &state.dialog {
            Dialog::Question(question) => {
                data.set_q_title(question.title.as_str().into());
                data.set_q_text(question.text.as_str().into());
                let rows: Vec<QuestionRow> = question
                    .rows
                    .iter()
                    .map(|(label, value)| QuestionRow {
                        label: (*label).into(),
                        value: value.as_str().into(),
                    })
                    .collect();
                let buttons: Vec<QuestionButton> = question
                    .buttons
                    .iter()
                    .map(|(id, label)| QuestionButton {
                        id: format!("http-dlg-{id}").into(),
                        label: (*label).into(),
                    })
                    .collect();
                data.set_q_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
                data.set_q_buttons(ModelRc::from(Rc::new(VecModel::from(buttons))));
                data.set_dialog(5);
            }
            Dialog::Form(form) => {
                data.set_f_title(form.title.into());
                data.set_f_label(form.field.unwrap_or_default().into());
                data.set_f_value(form.value.as_str().into());
                data.set_f_choices_label(form.choices_label.into());
                let choices = strings(form.choices.iter().map(|(label, _)| label.clone()));
                if !data.get_f_choices().iter().eq(choices.iter()) {
                    data.set_f_choices(choices);
                }
                data.set_f_chosen(form.chosen as i32);
                let (label, checked) = form.check.unwrap_or(("", false));
                data.set_f_check_label(label.into());
                data.set_f_checked(checked);
                let (label, checked) = form.second.unwrap_or(("", false));
                data.set_f_second_label(label.into());
                data.set_f_second(checked);
                data.set_f_note(form.note.as_str().into());
                data.set_f_lead(form.lead.as_str().into());
                data.set_f_use(matches!(
                    form.kind,
                    super::asking::FormKind::UseValue { .. }
                ));
                data.set_f_preview(Self::file_preview(form).into());
                data.set_f_primary(form.primary.into());
                data.set_f_error(form.error.as_str().into());
                data.set_dialog(6);
            }
            _ => {}
        }
    }
}
