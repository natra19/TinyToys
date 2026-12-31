//! What is typed into a field or a cell, and the check of the body that follows.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tt_format::{Format, Indent, Request, Style};
use tt_http::model::Body;
use tt_http::store::local::{LocalProxy, SecretName, Source};

use super::Inner;
use super::desktop::TimerKind;
use super::state::Dialog;
use super::sync_collections::inherited_auth;
use crate::request::{body, edit, params};

/// Checking waits until typing stops.
const VALIDATE_AFTER: Duration = Duration::from_millis(300);

fn format_of(body: &Body) -> Option<Format> {
    match body {
        Body::Json(_) => Some(Format::Json),
        Body::Xml(_) => Some(Format::Xml),
        _ => None,
    }
}

/// The variables may hold `{{names}}`, so only what cannot become JSON is called invalid.
fn graphql_status(variables: &str) -> String {
    let request = Request {
        format: Format::Json,
        text: variables,
        style: Style::Beautify,
        indent: Indent::Two,
    };
    let broken = !variables.trim().is_empty()
        && !variables.contains("{{")
        && tt_format::run(&request, &AtomicBool::new(false)).is_err();
    if broken {
        "The GraphQL variables are not valid JSON.".to_owned()
    } else {
        "Sent as JSON with POST".to_owned()
    }
}

fn checked(format: Format, text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let name = if format == Format::Json {
        "JSON"
    } else {
        "XML"
    };
    let request = Request {
        format,
        text,
        style: Style::Beautify,
        indent: Indent::Two,
    };
    match tt_format::run(&request, &AtomicBool::new(false)) {
        Ok(_) => format!(
            "Valid {name} · {} bytes · Variables are inserted as written.",
            text.len()
        ),
        // the reason may quote the body: it is shown, never logged
        Err(tt_format::Error::Syntax(error)) => format!(
            "Line {}, column {}: {}. It is sent as written.",
            error.at.line,
            error.at.column,
            error.reason.trim_end_matches('.')
        ),
        Err(error) => format!("{error} It is sent as written."),
    }
}

impl Inner {
    pub(crate) fn edited(&self, field: &str, text: &str) {
        if field == "import-curl" {
            self.command_typed(text);
            self.sync();
            return;
        }
        if self.edit_settings_field(field, text) || self.hover_variable(field, text) {
            self.sync();
            return;
        }
        let mut cell = field.splitn(3, ':');
        match (cell.next(), cell.next(), cell.next()) {
            (Some("env"), Some(row), Some(column)) => {
                if let (Ok(row), Some(editor)) =
                    (row.parse::<usize>(), &mut self.state.borrow_mut().env)
                {
                    let (name, value) = match column {
                        "name" => (Some(text), None),
                        _ => (None, Some(text)),
                    };
                    editor.edit(row, name, value);
                }
                if self.state.borrow().env.as_ref().is_some_and(|e| e.unsaved) {
                    self.environment_typed();
                }
            }
            (Some("cookie"), Some(row), Some(column)) => {
                if let Ok(row) = row.parse() {
                    self.edit_cookie(row, column, text);
                }
            }
            (Some("capture"), Some(row), Some(column)) => {
                if let Ok(row) = row.parse() {
                    self.edit_capture(row, column, text);
                }
            }
            (Some(table), Some(row), Some(column)) => self.edit_cell(table, row, column, text),
            _ => self.edit_field(field, text),
        }
        self.sync();
    }

    fn edit_cell(&self, table: &str, row: &str, column: &str, text: &str) {
        let Ok(row) = row.parse::<usize>() else {
            return;
        };
        let (name, value) = match column {
            "name" => (Some(text), None),
            _ => (None, Some(text)),
        };
        self.change(|draft| match table {
            "params" => params::edit(&mut draft.request, row, name, value),
            "headers" => edit::header(&mut draft.request, row, name, value),
            "form" => body::form(&mut draft.request.body, row, name, value),
            _ => {}
        });
    }

    fn edit_field(&self, field: &str, text: &str) {
        if self.edit_auth(field, text) {
            return;
        }
        match field {
            "url" => {
                // a URL is one line, whatever was dropped into it
                let url: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
                if self.state.borrow().current().draft.request.url != url {
                    self.change(|d| d.request.url = url);
                    self.state.borrow_mut().tab().message.clear();
                }
            }
            "body" => {
                if body::body_text(&self.state.borrow().current().draft.request.body) != text {
                    self.change(|d| body::set_body_text(&mut d.request.body, text));
                    self.state.borrow_mut().tab().body_status.clear();
                    self.validate_later();
                }
            }
            "gql-vars" => {
                self.change(|d| {
                    if let Body::Graphql { variables, .. } = &mut d.request.body {
                        text.clone_into(variables);
                    }
                });
                self.validate_later();
            }
            "file-path" => self.change(|d| body::set_file(&mut d.request.body, None, text)),
            "file-type" => self.change(|d| {
                if let Body::File { content_type, .. } = &mut d.request.body {
                    *content_type = (!text.is_empty()).then(|| text.to_owned());
                }
            }),
            "auth-name" => self.change(|d| edit::set_auth_name(&mut d.request.auth, text)),
            "auth-secret" => {
                if self.shown_secret() != text {
                    self.change(|d| {
                        edit::set_auth_secret(&mut d.request.auth, text);
                        d.typed_secret = true;
                    });
                }
            }
            "inherit-secret" => self.set_inherited_secret(text),
            "timeout" => {
                let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                let seconds = digits.parse::<u32>().ok().map(|s| s.clamp(1, 3600));
                self.change(|d| d.request.settings.timeout_ms = seconds.map(|s| s * 1000));
                self.state.borrow_mut().tab().timeout_text = Some(digits);
            }
            "proxy-address" => self.change(|d| {
                d.local.proxy = Some(LocalProxy::Manual(text.trim().to_owned()));
            }),
            "find" => {
                let changed = self.state.borrow().find.text != text;
                if changed {
                    text.clone_into(&mut self.state.borrow_mut().find.text);
                    self.search();
                }
            }
            "cookie-paste" | "cookie-for" => self.cookie_paste_typed(field, text),
            "history-filter" => {
                let mut state = self.state.borrow_mut();
                text.clone_into(&mut state.history.filter);
                state.history.selected = 0;
            }
            "search" => {
                let mut state = self.state.borrow_mut();
                text.clone_into(&mut state.books.query);
            }
            "form-name" => {
                if let Dialog::Form(form) = &mut self.state.borrow_mut().dialog {
                    text.clone_into(&mut form.value);
                    form.error.clear();
                }
            }
            "custom-method" => {
                text.clone_into(&mut self.typed_method.borrow_mut());
                let mut state = self.state.borrow_mut();
                if matches!(state.dialog, Dialog::Method(_)) {
                    state.dialog = Dialog::Method(String::new());
                }
            }
            _ => {}
        }
    }

    /// The value, on this PC, of a secret that a folder or the collection declares.
    fn set_inherited_secret(&self, text: &str) {
        let scope = self.scope();
        let (root, reference) = {
            let state = self.state.borrow();
            let draft = &state.current().draft;
            let reference = inherited_auth(&scope, &draft.request).1;
            (draft.collection.clone(), reference.map(str::to_owned))
        };
        let (Some(root), Some(reference)) = (root, reference) else {
            return;
        };
        let Some(key) = self.key_of(&root) else {
            return;
        };
        self.local
            .lock()
            .secrets
            .set(&key, SecretName::Auth(reference), text, true, Source::Typed);
        self.save_local();
    }

    /// What the secret field of Auth shows.
    pub(crate) fn shown_secret(&self) -> String {
        let scope = self.scope();
        let state = self.state.borrow();
        let auth = &state.current().draft.request.auth;
        edit::stored_reference(auth)
            .and_then(|reference| scope.stored.get(reference).cloned())
            .unwrap_or_else(|| edit::auth_fields(auth).1.to_owned())
    }

    pub(crate) fn validate_later(&self) {
        let me = self.me.clone();
        self.services.desktop.arm(
            TimerKind::Validate,
            VALIDATE_AFTER,
            Box::new(move || Self::run(&me, Self::validate)),
        );
    }

    fn validate(&self) {
        let (key, format, text) = {
            let state = self.state.borrow();
            let tab = state.current();
            let shown = &tab.draft.request.body;
            let (format, text) = match shown {
                Body::Graphql { variables, .. } => (None, variables),
                other => match format_of(other) {
                    Some(format) => (Some(format), &body::body_text(other).to_owned()),
                    None => return,
                },
            };
            (tab.key, format, text.to_owned())
        };
        let job = self.job(
            move || {
                let status = match format {
                    Some(format) => checked(format, &text),
                    None => graphql_status(&text),
                };
                (status, text)
            },
            move |window, (status, text)| {
                if let Some(tab) = window.state.borrow_mut().by_key(key) {
                    let now = match &tab.draft.request.body {
                        Body::Graphql { variables, .. } => variables,
                        other => body::body_text(other),
                    };
                    if now == text {
                        tab.body_status = status;
                    }
                }
                window.sync();
            },
        );
        self.services.desktop.run(job);
    }

    pub(crate) fn beautify(&self) {
        let (key, format, text) = {
            let state = self.state.borrow();
            let tab = state.current();
            let body = &tab.draft.request.body;
            let Some(format) = format_of(body) else {
                return;
            };
            (tab.key, format, body::body_text(body).to_owned())
        };
        let job = self.job(
            move || {
                let request = Request {
                    format,
                    text: &text,
                    style: Style::Beautify,
                    indent: Indent::Two,
                };
                let formatted = tt_format::run(&request, &AtomicBool::new(false)).ok();
                (formatted.map(|f| f.text), text)
            },
            move |window, (formatted, before)| {
                if let Some(formatted) = formatted
                    && let Some(tab) = window.state.borrow_mut().by_key(key)
                    && body::body_text(&tab.draft.request.body) == before
                {
                    body::set_body_text(&mut tab.draft.request.body, &formatted);
                    tab.draft.unsaved = true;
                }
                window.validate();
                window.sync();
            },
        );
        self.services.desktop.run(job);
    }
}
