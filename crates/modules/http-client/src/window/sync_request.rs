//! Copies the current request into the window.

use super::Inner;
use super::captures;
use super::state::Session;
use super::sync::{Automatic, PREVIEW, line_numbers, marked, row, update_rows, with_blank};
use super::sync_collections::inherited_auth;
use crate::environments::marks;
use crate::request::body::{self, body_kind};
use crate::request::edit::{self, MAX_EDITED, TEXT_TYPES};
use crate::request::prepare::{BAD_PROXY, Scope, origin};
use crate::trust::text;
use crate::ui::{CaptureRow, HttpData, LineMark, TableRow};
use slint::SharedString;
use tt_core::settings::{HttpClient as Stored, ProxyMode};
use tt_http::model::{ApiKeyPlacement, Auth, Body, CaptureKeep, FieldValue, HttpVersion};
use tt_http::store::limits::check_request;
use tt_http::store::local::LocalProxy;

impl Inner {
    pub(super) fn sync_request(
        &self,
        data: &HttpData<'_>,
        tab: &Session,
        stored: &Stored,
        automatic: &[Automatic],
        scope: &Scope,
    ) {
        let draft = &tab.draft;
        let request = &draft.request;
        data.set_method(text::shown(&request.method, 20).into());
        data.set_url(request.url.as_str().into());
        data.set_sending(tab.running());
        data.set_message(text::shown(&tab.message, 1_000).into());
        data.set_message_warning(tab.warning);
        data.set_section(tab.section as i32);
        let checked_off = !draft.local.certificate_off.is_empty()
            && origin(request, scope).is_some_and(|o| draft.local.certificate_off.contains(&o));
        data.set_unchecked(checked_off || tab.outcome().is_some_and(|o| o.unchecked));

        // a URL above the limit would be a table of millions of rows
        let params = match check_request(request) {
            Ok(()) => crate::request::params::rows(request),
            Err(_) => Vec::new(),
        };
        let counted = |name: &str, count: usize| match count {
            0 => SharedString::from(name),
            n => format!("{name} {n}").into(),
        };
        let used = params.iter().filter(|r| r.enabled).count();
        data.set_params_label(counted("Params", used));
        let own = request.headers.iter().filter(|r| r.enabled).count();
        let added = automatic.iter().filter(|a| a.on).count();
        data.set_headers_label(counted("Headers", own + added));
        update_rows(
            &self.models.params,
            with_blank(
                params
                    .iter()
                    .map(|r| marked(row(r.enabled, &r.name, &r.value), scope))
                    .collect(),
            ),
        );
        let mut headers = with_blank(
            request
                .headers
                .iter()
                .map(|r| marked(row(r.enabled, &r.name, &r.value), scope))
                .collect(),
        );
        if tab.show_auto {
            headers.extend(automatic.iter().map(|a| TableRow {
                tag: a.tag.as_str().into(),
                fixed: true,
                ..row(a.on, &a.name, &a.value)
            }));
        }
        update_rows(&self.models.headers, headers);
        data.set_auto_count(automatic.len() as i32);
        data.set_show_auto(tab.show_auto);
        self.sync_body(data, tab, scope);

        data.set_auth_kind(edit::auth_kind(&request.auth).map_or(-1, |k| k as i32));
        let (name, _) = edit::auth_fields(&request.auth);
        data.set_auth_name(name.into());
        data.set_auth_revealed(tab.revealed);
        let (mut note, mut inherited) = (String::new(), None);
        if request.auth == Auth::Inherit {
            (note, inherited) = inherited_auth(scope, request);
        }
        data.set_auth_note(note.into());
        data.set_inherit_open(request.auth == Auth::Inherit && draft_has_source(scope, request));
        data.set_auth_inherit_label("Inherit from folder".into());
        data.set_auth_no_inherit(false);
        data.set_body_marks(body_marks(&request.body, scope));
        data.set_inherit_secret(inherited.is_some());
        data.set_inherit_value(
            inherited
                .and_then(|key| scope.stored.get(key))
                .map_or_else(SharedString::new, |value| value.as_str().into()),
        );
        let query = matches!(
            request.auth,
            Auth::ApiKey {
                placement: ApiKeyPlacement::Query,
                ..
            }
        );
        data.set_auth_placement(i32::from(query));
        self.sync_auth(data, tab, scope);

        self.sync_settings(data, tab, stored, checked_off, scope);
    }

    pub(super) fn sync_settings(
        &self,
        data: &HttpData<'_>,
        tab: &Session,
        stored: &Stored,
        checked_off: bool,
        scope: &Scope,
    ) {
        let draft = &tab.draft;
        let request = &draft.request;
        let settings = &request.settings;
        let typed = tab.timeout_text.clone();
        let timeout = typed.unwrap_or_else(|| {
            settings
                .timeout_ms
                .map_or_else(String::new, |ms| (ms / 1000).to_string())
        });
        data.set_timeout(timeout.into());
        data.set_timeout_default(stored.timeout_seconds.to_string().into());
        data.set_follow(settings.follow_redirects.unwrap_or(stored.follow_redirects));
        data.set_check_certificates(!checked_off);
        data.set_check_enabled(origin(request, scope).is_some());
        let (proxy, address) = match &draft.local.proxy {
            None => (0, ""),
            Some(LocalProxy::None) => (1, ""),
            Some(LocalProxy::Manual(address)) => (2, address.as_str()),
        };
        data.set_proxy(proxy);
        data.set_proxy_address(address.into());
        let note = match proxy {
            0 => match stored.proxy {
                ProxyMode::System => "From settings: System",
                ProxyMode::None => "From settings: None",
                ProxyMode::Manual => "From settings: Manual",
            },
            2 if address.is_empty() || !Stored::takes_proxy_address(address) => BAD_PROXY,
            _ => "",
        };
        data.set_proxy_note(note.into());
        data.set_http_version(i32::from(settings.http_version == HttpVersion::Http11));
    }

    pub(super) fn sync_body(&self, data: &HttpData<'_>, tab: &Session, scope: &Scope) {
        let body = &tab.draft.request.body;
        data.set_body_kind(body_kind(body) as i32);
        let text = body::body_text(body);
        let large = text.len() > MAX_EDITED;
        data.set_body_too_large(large);
        if large {
            let mut end = PREVIEW;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            data.set_body_text("".into());
            data.set_body_lines("".into());
            data.set_body_note(format!("{}…", &text[..end]).into());
            data.set_body_status("Too large to edit here. Send it from a file.".into());
        } else {
            data.set_body_text(text.into());
            data.set_body_lines(line_numbers(text).into());
            data.set_body_note("".into());
            data.set_body_status(helper_line(body, &tab.body_status).into());
        }
        let (variables, file, file_type) = match body {
            Body::Graphql { variables, .. } => (variables.as_str(), "", ""),
            Body::File { file, content_type } => {
                ("", file.as_str(), content_type.as_deref().unwrap_or(""))
            }
            _ => ("", "", ""),
        };
        let large_variables = variables.len() > MAX_EDITED;
        data.set_gql_too_large(large_variables);
        if large_variables {
            let mut end = PREVIEW;
            while !variables.is_char_boundary(end) {
                end -= 1;
            }
            data.set_gql_variables("".into());
            data.set_gql_lines("".into());
            data.set_gql_note(format!("{}…", &variables[..end]).into());
        } else {
            data.set_gql_variables(variables.into());
            data.set_gql_lines(line_numbers(variables).into());
            data.set_gql_note("".into());
        }
        if large_variables && !large {
            data.set_body_status("Too large to edit here.".into());
        }
        data.set_file_path(file.into());
        data.set_file_type(file_type.into());
        let file_note = match tab.file_notes.get(file).map(String::as_str) {
            None | Some("") => String::new(),
            Some(size) if size.ends_with('B') || size.ends_with("bytes") => {
                format!("{size}, sent from disk")
            }
            Some(other) => other.to_owned(),
        };
        data.set_file_note(file_note.into());
        let text_type = match body {
            Body::Text(text) => text
                .content_type
                .as_deref()
                .and_then(|t| TEXT_TYPES.iter().position(|known| *known == t))
                .unwrap_or(0),
            _ => 0,
        };
        data.set_text_type(text_type as i32);
        let rows: Vec<TableRow> = body::fields(body)
            .iter()
            .map(|field| match &field.value {
                FieldValue::Text(value) => marked(row(field.enabled, &field.name, value), scope),
                FieldValue::File(path) => TableRow {
                    file: true,
                    note: tab
                        .file_notes
                        .get(path)
                        .map(String::as_str)
                        .unwrap_or("")
                        .into(),
                    ..marked(row(field.enabled, &field.name, path), scope)
                },
            })
            .collect();
        update_rows(&self.models.form, with_blank(rows));
        self.sync_captures(data, tab);
    }

    fn sync_captures(&self, data: &HttpData<'_>, tab: &Session) {
        let rows = &tab.draft.request.captures;
        let count = rows.len();
        data.set_captures_label(if count == 0 {
            "Captures".into()
        } else {
            format!("Captures {count}").into()
        });
        let rows = rows
            .iter()
            .map(|c| CaptureRow {
                source: captures::source_index(c.from) as i32,
                path: c.path.as_str().into(),
                variable: c.variable.as_str().into(),
                keep: i32::from(c.keep == CaptureKeep::OnThisPc),
                secret: c.secret,
            })
            .collect();
        super::sync::update(&self.models.captures, rows);
    }
}

/// Whether an inheriting request has something above it to open.
fn draft_has_source(scope: &Scope, request: &tt_http::model::Request) -> bool {
    let folders: Vec<&tt_http::model::Folder> = scope.folders.iter().collect();
    tt_http::assemble::effective_auth(request, &folders, scope.collection.as_ref())
        .1
        .is_some()
}

/// At most this many highlights in the body editor.
const BODY_MARKS: usize = 200;

/// The variables of the body editor, by line.
fn body_marks(body: &Body, scope: &Scope) -> slint::ModelRc<LineMark> {
    let text = body::body_text(body);
    let marked: Vec<LineMark> = if text.len() > MAX_EDITED {
        Vec::new()
    } else {
        text.split('\n')
            .enumerate()
            .filter(|(_, line)| line.contains("{{"))
            .flat_map(|(at, line)| {
                marks(line, scope).into_iter().map(move |mark| LineMark {
                    line: i32::try_from(at).unwrap_or(i32::MAX),
                    prefix: mark.prefix.into(),
                    text: mark.text.into(),
                    missing: mark.missing,
                })
            })
            .take(BODY_MARKS)
            .collect()
    };
    slint::ModelRc::new(slint::VecModel::from(marked))
}

/// The one line below the editor: what is wrong, or else what the editor does by itself.
fn helper_line(body: &Body, status: &str) -> String {
    const PAIRS: &str = "Pairs close automatically · Tab indents · Esc then Tab leaves the editor";
    const TAGS: &str = "Closing tags are added automatically · Esc then Tab leaves the editor";
    let (help, valid) = match body {
        Body::Json(_) => (PAIRS, "Valid JSON"),
        Body::Xml(_) => (TAGS, "Valid XML"),
        Body::Graphql { .. } if status.is_empty() || status == "Sent as JSON with POST" => {
            return format!("Sent as JSON with POST · {PAIRS}");
        }
        _ => return status.to_owned(),
    };
    if status.is_empty() {
        help.to_owned()
    } else if status.starts_with(valid) {
        format!("{valid} · {help}")
    } else {
        status.to_owned()
    }
}
