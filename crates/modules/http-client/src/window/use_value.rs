//! `Save as variable`: the value on the caret's line of a pretty JSON response becomes a
//! variable, and a capture if it shall follow every send.

use tt_http::capture::{self, CaptureError, path_at};
use tt_http::model::{Capture, CaptureKeep, CaptureSource};

use super::Inner;
use super::asking::{Form, FormKind};
use super::state::{Dialog, RES_BODY, View};
use crate::trust::text;

const NOTHING: &str = "Put the caret on a value first.";

/// The path of the value on a line of pretty-printed JSON.
fn path_on_line(json: &str, line: usize) -> Option<String> {
    let start: usize = json.split_inclusive('\n').take(line).map(str::len).sum();
    let rest = json.get(start..)?;
    let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    path_at(json, start + indent)
}

/// The last name of a path, as the variable's first guess.
fn name_of(path: &str) -> String {
    let last = path.rsplit(['.', '[']).next().unwrap_or(path);
    last.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        .skip_while(char::is_ascii_digit)
        .collect()
}

impl Inner {
    pub(crate) fn use_value(&self) -> bool {
        let line = self.viewer.selected_row();
        let found = {
            let state = self.state.borrow();
            let tab = state.current();
            let shown = tab.res_tab == RES_BODY && tab.view == View::Pretty;
            state
                .rendered
                .as_ref()
                .filter(|_| shown && tab.outcome().is_some())
                .and_then(|r| r.document.clone())
                .map(|document| (tab.key, document))
        };
        let Some((tab, document)) = found else {
            self.toast(NOTHING);
            return true;
        };
        // reading a large document for the path takes a while
        let job = self.job(
            move || path_on_line(document.text(), line),
            move |window, path| match path {
                Some(path) => window.ask_value(tab, path),
                None => window.toast(NOTHING),
            },
        );
        self.services.desktop.run(job);
        true
    }

    /// The row goes to the request the value was taken from, shown or not by now.
    fn add_capture(&self, tab: u64, row: Capture) {
        if self.state.borrow().current().key == tab {
            self.change(|draft| draft.request.captures.push(row));
        } else if let Some(session) = self.state.borrow_mut().by_key(tab) {
            session.draft.request.captures.push(row);
            session.draft.unsaved = true;
        }
    }

    fn ask_value(&self, tab: u64, path: String) {
        let from = match path.as_str() {
            "$" => "Entire response ($)".to_owned(),
            path => format!("From {}", text::shown(path, 400)),
        };
        let using = self
            .state
            .borrow_mut()
            .by_key(tab)
            .map(|session| session.sent_using.clone())
            .unwrap_or_default();
        let value = name_of(&path);
        let kind = FormKind::UseValue { tab, path };
        let mut form = Form::new(kind, "Save as variable", "Save variable");
        form.field = Some("Variable");
        form.value = value;
        form.check = Some(("Update after every send", false));
        form.second = Some(("Secret: keep it hidden", false));
        form.lead = match using.as_str() {
            "" | "None" => format!("{from}\nSent without an environment"),
            using => format!("{from}\nSent using {using}"),
        };
        // a question that came up meanwhile stays: its send waits for it
        if !matches!(self.state.borrow().dialog, Dialog::None) {
            self.toast("Answer the open question first, then use the value again.");
            return;
        }
        self.ask(Dialog::Form(form));
        self.sync();
    }

    /// Sets the variable from the shown response; `update` also adds the capture row.
    pub(crate) fn save_value(
        &self,
        tab: u64,
        path: &str,
        variable: &str,
        update: bool,
        secret: bool,
    ) -> Result<(), String> {
        let row = Capture {
            from: CaptureSource::Json,
            path: path.to_owned(),
            variable: variable.to_owned(),
            secret,
            keep: CaptureKeep::UntilClosed,
        };
        // where the send's own captures went, whatever is selected now
        let (outcome, holder) = {
            let mut state = self.state.borrow_mut();
            let tab = state.by_key(tab);
            (
                tab.as_ref().and_then(|t| t.outcome().cloned()),
                tab.and_then(|t| t.holder.clone()),
            )
        };
        let Some(holder) = holder else {
            return Err("That environment is gone. Send again.".to_owned());
        };
        let Some(outcome) = outcome else {
            return Err(NOTHING.to_owned());
        };
        // the one mistake the form can still correct
        let response = capture::Response {
            origin: &outcome.origin.clone(),
            status: outcome.status,
            headers: &[],
            set_cookies: &[],
            body: None,
            truncated: false,
        };
        let row_alone = std::slice::from_ref(&row);
        if let Some(Err(error @ CaptureError::Name)) =
            capture::capture(row_alone, &response).first()
        {
            return Err(error.to_string());
        }
        // the body is read and parsed off the UI thread
        let job = self.job(
            move || {
                let body = outcome.body.read(usize::MAX).ok()?;
                let body = String::from_utf8_lossy(&body);
                Some(capture::capture(
                    std::slice::from_ref(&row),
                    &capture::Response {
                        // the server the value came from, after its redirects
                        origin: &outcome.origin,
                        status: outcome.status,
                        headers: &outcome.headers,
                        set_cookies: &[],
                        body: Some(&body),
                        truncated: false,
                    },
                ))
                .map(|captured| (captured, row))
            },
            move |window, read| {
                let failed = match read {
                    None => Some("Couldn't read the stored response. Send again.".to_owned()),
                    Some((captured, row)) => match captured.first() {
                        Some(Err(error)) => Some(error.to_string()),
                        _ => {
                            window.apply_captures(&holder, None, &[], captured);
                            if update {
                                window.add_capture(tab, row);
                            }
                            None
                        }
                    },
                };
                if let Some(message) = failed
                    && let Some(session) = window.state.borrow_mut().by_key(tab)
                {
                    session.say(message, true);
                }
                window.sync();
            },
        );
        self.services.desktop.run(job);
        Ok(())
    }
}

impl Inner {
    /// The environment and collection a Send of the current request uses, by name.
    pub(super) fn sent_using(&self) -> String {
        let scope = self.scope();
        let environment = match scope.environment.as_str() {
            "" => "None".to_owned(),
            id => text::name(scope.names.get(id).map_or(id, String::as_str)),
        };
        match &scope.collection {
            Some(collection) => format!("{environment} · {}", text::name(&collection.name)),
            None => environment,
        }
    }
}
