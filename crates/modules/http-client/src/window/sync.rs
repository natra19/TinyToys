//! Pushes the state into the window. Models are changed row by row, so that the field being
//! typed into stays where it is.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_http::assemble::{HeaderSource, inherited_headers};
use tt_http::model::Folder;
use tt_http::store::limits::check_request;

use super::Inner;
use super::sync_collections::{same_marks, var_marks};
use crate::adapters::now_ms;
use crate::history;
use crate::request::curl::SHELLS;
use crate::request::edit::TEXT_TYPES;
use crate::request::prepare::{Scope, glanced};
use crate::trust::text;
use crate::ui::{
    CaptureRow, CookieRow, EnvRow, HistoryLine, HttpData, HttpWindow, LeftRow, TabItem, TableRow,
    TransferData, TreeItem,
};

/// What a huge body shows of itself.
pub(super) const PREVIEW: usize = 4 * 1024;

pub(crate) struct Models {
    pub(super) tabs: Rc<VecModel<TabItem>>,
    pub(super) params: Rc<VecModel<TableRow>>,
    pub(super) headers: Rc<VecModel<TableRow>>,
    pub(super) form: Rc<VecModel<TableRow>>,
    pub(super) history: Rc<VecModel<HistoryLine>>,
    pub(crate) cookies: Rc<VecModel<CookieRow>>,
    pub(crate) cookie_lines: Rc<VecModel<crate::ui::CookieLine>>,
    pub(super) auth_rows: Rc<VecModel<crate::ui::AuthRow>>,
    pub(crate) captures: Rc<VecModel<CaptureRow>>,
    pub(crate) tree: Rc<VecModel<TreeItem>>,
    pub(crate) env: Rc<VecModel<EnvRow>>,
    pub(super) set_headers: Rc<VecModel<TableRow>>,
    pub(super) set_variables: Rc<VecModel<EnvRow>>,
    pub(super) report: Rc<VecModel<LeftRow>>,
    pub(super) export: Rc<VecModel<LeftRow>>,
}

impl Models {
    pub(crate) fn new(ui: &HttpWindow) -> Self {
        let models = Self {
            tabs: Rc::default(),
            params: Rc::default(),
            headers: Rc::default(),
            form: Rc::default(),
            history: Rc::default(),
            cookies: Rc::default(),
            cookie_lines: Rc::default(),
            captures: Rc::default(),
            auth_rows: Rc::default(),
            tree: Rc::default(),
            env: Rc::default(),
            set_headers: Rc::default(),
            set_variables: Rc::default(),
            report: Rc::default(),
            export: Rc::default(),
        };
        let transfer = ui.global::<TransferData<'_>>();
        transfer.set_report_rows(ModelRc::from(models.report.clone()));
        transfer.set_export_rows(ModelRc::from(models.export.clone()));
        let data = ui.global::<HttpData<'_>>();
        data.set_tabs(ModelRc::from(models.tabs.clone()));
        data.set_params(ModelRc::from(models.params.clone()));
        data.set_headers(ModelRc::from(models.headers.clone()));
        data.set_form(ModelRc::from(models.form.clone()));
        data.set_history(ModelRc::from(models.history.clone()));
        data.set_cookies(ModelRc::from(models.cookies.clone()));
        ui.global::<crate::ui::CookieData<'_>>()
            .set_lines(ModelRc::from(models.cookie_lines.clone()));
        data.set_auth_rows(ModelRc::from(models.auth_rows.clone()));
        data.set_captures(ModelRc::from(models.captures.clone()));
        data.set_tree(ModelRc::from(models.tree.clone()));
        data.set_env_rows(ModelRc::from(models.env.clone()));
        data.set_set_headers(ModelRc::from(models.set_headers.clone()));
        data.set_set_vars(ModelRc::from(models.set_variables.clone()));
        data.set_text_types(strings(TEXT_TYPES.iter().map(|t| (*t).to_owned())));
        data.set_shells(strings(SHELLS.iter().map(|(_, name)| (*name).to_owned())));
        models
    }
}

pub(crate) fn strings(items: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = items.map(Into::into).collect();
    ModelRc::new(VecModel::from(items))
}

pub(crate) fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, items: Vec<T>) {
    let count = items.len();
    for (at, item) in items.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) if old == item => {}
            Some(_) => model.set_row_data(at, item),
            None => model.push(item),
        }
    }
    while model.row_count() > count {
        model.remove(model.row_count() - 1);
    }
}

pub(super) fn row(checked: bool, name: &str, value: &str) -> TableRow {
    TableRow {
        checked,
        name: name.into(),
        value: value.into(),
        ..TableRow::default()
    }
}

pub(super) fn marked(mut row: TableRow, scope: &Scope) -> TableRow {
    let marks = var_marks(&row.value, scope);
    if marks.row_count() > 0 {
        row.marks = marks;
    }
    row
}

/// As [`update`]; a row with equal marks is left alone, whichever model holds them.
pub(super) fn update_rows(model: &VecModel<TableRow>, items: Vec<TableRow>) {
    let count = items.len();
    for (at, mut item) in items.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) => {
                if same_marks(&old.marks, &item.marks) {
                    item.marks = old.marks.clone();
                }
                if old != item {
                    model.set_row_data(at, item);
                }
            }
            None => model.push(item),
        }
    }
    while model.row_count() > count {
        model.remove(model.row_count() - 1);
    }
}

pub(super) fn with_blank(mut rows: Vec<TableRow>) -> Vec<TableRow> {
    rows.push(TableRow {
        blank: true,
        ..TableRow::default()
    });
    rows
}

/// A multipart boundary is random: the row would change at every keystroke.
fn shown_value(value: String) -> String {
    match value.split_once("boundary=") {
        Some((start, _)) if start.starts_with("multipart/form-data") => {
            format!("{start}boundary=…")
        }
        _ => value,
    }
}

/// The headers from the collection and folders.
fn inherited_rows(scope: &Scope, request: &tt_http::model::Request) -> Vec<Automatic> {
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    inherited_headers(scope.collection.as_ref(), &folders, request)
        .into_iter()
        .map(|inherited| Automatic {
            name: inherited.row.name.clone(),
            value: inherited.row.value.clone(),
            tag: format!("from {}", text::name(inherited.from)),
            on: true,
            removable: true,
        })
        .collect()
}

/// A header the app adds, shown dimmed.
pub(crate) struct Automatic {
    pub(crate) name: String,
    pub(super) value: String,
    pub(super) tag: String,
    pub(crate) on: bool,
    pub(crate) removable: bool,
}

pub(super) fn line_numbers(text: &str) -> String {
    let lines = text.split('\n').count();
    (1..=lines)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

impl Inner {
    /// The rows the app adds: from Auth, then the automatic ones, unchecked ones included.
    pub(crate) fn automatic_rows(&self) -> Vec<Automatic> {
        let scope = self.scope();
        let state = self.state.borrow();
        let request = &state.current().draft.request;
        // headers do not depend on where the request goes
        let mut probe = request.clone();
        "http://localhost/".clone_into(&mut probe.url);
        let mut rows: Vec<Automatic> = glanced(&probe, &scope)
            .map(|wire| {
                wire.headers
                    .iter()
                    .filter(|h| matches!(h.source, HeaderSource::Auth | HeaderSource::Auto))
                    // the boundary is new for every Send
                    .map(|h| {
                        let auto = h.source == HeaderSource::Auto;
                        Automatic {
                            name: h.name.masked(),
                            value: shown_value(h.value.masked()),
                            tag: if auto { "auto" } else { "from Auth" }.to_owned(),
                            on: true,
                            removable: auto,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.extend(inherited_rows(&scope, request));
        rows.extend(request.skip_headers.iter().map(|name| Automatic {
            name: name.clone(),
            value: String::new(),
            tag: "auto".to_owned(),
            on: false,
            removable: true,
        }));
        rows
    }

    pub(crate) fn history_lines(&self) -> Vec<history::Line> {
        let state = self.state.borrow();
        history::lines(&state.history.entries, &state.history.filter, now_ms())
    }

    /// Everything but the viewer's text.
    pub(crate) fn sync(&self) {
        // the table is left: what was typed into it is written
        if !self.state.borrow().env_open {
            self.flush_environment();
        }
        self.note_files();
        let automatic = self.automatic_rows();
        let scope = self.scope();
        let missing = self.missing_names(&scope);
        let secret = self.shown_secret();
        self.arrange_cookies(&scope);
        let history = if self.state.borrow().history.open {
            self.history_lines()
        } else {
            Vec::new()
        };
        {
            let state = self.state.borrow();
            let data = self.ui.global::<HttpData<'_>>();
            let tab = state.current();
            let stored = self.stored.borrow();
            update(
                &self.models.tabs,
                state
                    .tabs
                    .iter()
                    .map(|t| TabItem {
                        method: text::shown(&t.draft.request.method, 10).into(),
                        title: text::name(&t.draft.tab_title()).into(),
                        unsaved: t.draft.unsaved,
                        preview: t.draft.preview,
                    })
                    .collect(),
            );
            data.set_active(state.active as i32);
            self.sync_request(&data, tab, &stored, &automatic, &scope);
            if data.get_message().is_empty()
                && let Err(over) = check_request(&tab.draft.request)
            {
                data.set_message(format!("Too large to show: {over}.").into());
                data.set_message_warning(true);
            }
            data.set_auth_secret(secret.as_str().into());
            if data.get_message().is_empty()
                && let Some(name) = missing.first()
            {
                let name = text::name(name);
                data.set_message(format!("No value for {{{{{name}}}}}.").into());
                data.set_message_warning(true);
                data.set_message_action("Define".into());
            } else {
                data.set_message_action("".into());
            }
            self.sync_picker(&data);
            self.sync_environments(&data, &state);
            self.sync_completion(&data, &state);
            self.sync_response(&data, tab);
            self.sync_timeline(tab);
            self.sync_cookies(&data, &scope);
            data.set_split(i32::from(stored.split));
            data.set_drawer(state.narrow);
            data.set_sidebar(if state.narrow {
                state.drawer_open
            } else {
                stored.sidebar
            });
            data.set_pane(state.pane as i32);
            data.set_url_focus_serial(state.url_focus);
            self.sync_find(&data, &state);
            data.set_history_open(state.history.open);
            data.set_history_filter(state.history.filter.as_str().into());
            data.set_history_selected(state.history.selected as i32);
            data.set_history_bodies(stored.history_bodies);
            update(
                &self.models.history,
                history
                    .iter()
                    .map(|line| HistoryLine {
                        id: line.id as i32,
                        when: line.when.as_str().into(),
                        method: text::shown(&line.method, 10).into(),
                        url: text::shown(&line.url, 500).into(),
                        status: text::name(&line.status).into(),
                        time: line.time.as_str().into(),
                        size: line.size.as_str().into(),
                    })
                    .collect(),
            );
            self.sync_dialog(&data, &state.dialog);
            self.sync_collections(&data, &state, &scope);
        }
        self.sync_request_cookies(&scope);
        self.render();
        // after the render, which may have started a decode
        self.sync_picture(&self.ui.global::<HttpData<'_>>());
    }

    pub(crate) fn answer_paste(&self, field: &str, text: &str, caret: usize) {
        let data = self.ui.global::<HttpData<'_>>();
        data.set_paste_key(field.into());
        data.set_paste_text(text.into());
        data.set_paste_caret(caret as i32);
        data.set_paste_serial(self.number() as i32);
    }
}
