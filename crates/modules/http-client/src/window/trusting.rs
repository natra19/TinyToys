//! What happens between a prepared request and its first byte: the body file is judged, the
//! stored secrets are checked against the host, and the user is asked where that says so.

use slint::ComponentHandle;
use std::sync::mpsc;

use tt_http::assemble::{Origin, PartValue, Wire, WireBody};
use tt_http::mask;
use tt_http::multipart::{self, MultipartError};
use tt_http::redirect::MIN_SEARCHED;
use tt_http::store::local::SecretName;
use tt_win::file_dialog::Request as FileRequest;

use super::Inner;
use super::asking::{Ask, Outgoing, Pick, Question, host_question};
use super::file_rows::{MAX_ASKED, file_rows, too_many_files};
use super::state::{Dialog, Response};
use crate::trust::SecretRef;
use crate::trust::{self, text};

pub(crate) const UNSAVED: &str = "None (unsaved request)";

pub(crate) const BODY_TOO_LARGE: &str = "The files and fields together are larger than 2 GB, \
                                         the most that can be sent. Nothing was sent.";

/// Why a multipart body with files of these lengths can't be sent.
pub(crate) fn body_refusal(wire: &Wire, lengths: &[u64]) -> Option<String> {
    let WireBody::Multipart(parts) = &wire.body else {
        return None;
    };
    match multipart::layout(parts, &multipart::boundary_of(wire), lengths) {
        Ok(_) => None,
        Err(MultipartError::TooLarge) => Some(BODY_TOO_LARGE.to_owned()),
        Err(error) => Some(error.to_string()),
    }
}

/// What the request thread asks about a redirect.
pub(crate) struct RedirectQuestion {
    pub(crate) tab: u64,
    pub(crate) job: u64,
    /// The stored secrets that the next request would carry.
    pub(crate) refs: Vec<trust::SecretRef>,
    pub(crate) origin: Origin,
    /// The new host with any secret part hidden.
    pub(crate) host: String,
    /// Every file of the body that would go along.
    pub(crate) files: Vec<std::path::PathBuf>,
    pub(crate) answer: mpsc::Sender<bool>,
}

impl Inner {
    pub(crate) fn collection_of(&self, tab: u64) -> Option<(std::path::PathBuf, String)> {
        let mut state = self.state.borrow_mut();
        let root = state.by_key(tab)?.draft.collection.clone()?;
        let name = state.books.get(&root).map(|book| text::name(book.name()))?;
        Some((root, name))
    }

    /// The last step before the request leaves.
    pub(crate) fn check_trust(&self, mut outgoing: Outgoing) {
        // files and size passed: now the token may be renewed
        if let Some(task) = outgoing.refresh.take() {
            self.next_check(task);
            return;
        }
        let origin = outgoing.prepared.wire.url.origin();
        let verdict = trust::verdict(&self.local.lock(), &outgoing.prepared.secrets, &origin);
        if verdict.ask.is_empty() {
            self.record_hosts(&verdict.bind, &origin);
            self.start(outgoing);
            return;
        }
        let host = trust::origin_shown(&origin, &outgoing.prepared.wire.url.authority().masked());
        let collection = self
            .collection_of(outgoing.tab)
            .map_or_else(|| UNSAVED.to_owned(), |(_, name)| name);
        let scrub = outgoing.prepared.wire.secrets.clone();
        let used_before: Vec<String> = verdict
            .used_before
            .iter()
            .map(|origin| scrub.scrub(origin))
            .collect();
        // typed here and never sent: bound by either sending button, so named too
        let asked: Vec<_> = verdict.ask.iter().chain(&verdict.bind).cloned().collect();
        let ask = Ask::Host {
            outgoing,
            ask: verdict.ask,
            bind: verdict.bind,
            origin,
        };
        self.put_question(host_question(
            ask,
            &asked,
            &collection,
            host,
            &used_before,
            "Nothing has been sent.",
        ));
        self.sync();
    }

    /// The request thread asks: a redirect would take secrets or a file to another host.
    pub(crate) fn ask_redirect(&self, question: RedirectQuestion) {
        let RedirectQuestion {
            tab,
            job,
            refs,
            origin,
            host,
            files,
            answer,
        } = question;
        let waiting = self.state.borrow_mut().by_key(tab).is_some_and(
            |tab| matches!(&tab.response, Response::Waiting(waiting) if waiting.job == job),
        );
        // dropping `answer` says no
        if !waiting {
            return;
        }
        let verdict = trust::verdict(&self.local.lock(), &refs, &origin);
        let collection = self
            .collection_of(tab)
            .map_or_else(|| UNSAVED.to_owned(), |(_, name)| name);
        // without a file to ask about, a question names every secret that goes along
        let asked = if verdict.ask.is_empty() && files.is_empty() {
            refs
        } else {
            verdict.ask
        };
        let host = trust::origin_shown(&origin, &host);
        let ask = Ask::Redirect {
            tab,
            ask: asked.clone(),
            origin,
            answer,
        };
        let note = "The server redirected there; nothing has been sent to the new host.";
        if files.len() > MAX_ASKED {
            // dropping the question says no
            drop(ask);
            self.tell(tab, too_many_files(files.len()));
            self.sync();
            return;
        }
        let root = self.collection_of(tab).map(|(root, _)| root);
        let files = file_rows(&files, root.as_deref());
        let many = files.len() > 1;
        let question = if asked.is_empty() && !files.is_empty() {
            let mut rows = vec![("Collection", collection), ("New host", host)];
            let count = files.len();
            rows.extend(files);
            Question {
                title: if many {
                    format!("Send {count} files to a new host?")
                } else {
                    "Send a file to a new host?".to_owned()
                },
                rows,
                text: note.to_owned(),
                buttons: vec![
                    (
                        "once",
                        if many {
                            "Send the files"
                        } else {
                            "Send the file"
                        },
                    ),
                    ("no", "Don't send"),
                ],
                ask,
            }
        } else {
            let mut question =
                host_question(ask, &asked, &collection, host, &verdict.used_before, note);
            question.rows.extend(files);
            question
        };
        self.put_question(question);
        self.sync();
    }

    pub(crate) fn record_hosts(&self, refs: &[trust::SecretRef], origin: &Origin) {
        if refs.is_empty() {
            return;
        }
        trust::allow(&mut self.local.lock(), refs, origin);
        self.save_local();
    }

    /// The user's answer to `Ask::Host` and `Ask::Redirect`.
    pub(crate) fn answer_host(&self, ask: Ask, button: &str) {
        match ask {
            Ask::Host {
                outgoing,
                ask,
                mut bind,
                origin,
            } => {
                if button == "no" {
                    return;
                }
                if button == "always" {
                    bind.extend(ask);
                }
                self.record_hosts(&bind, &origin);
                self.start(outgoing);
            }
            Ask::Redirect {
                ask,
                origin,
                answer,
                ..
            } => {
                if button == "always" {
                    self.record_hosts(&ask, &origin);
                }
                // fails only if the request is gone already
                let _ = answer.send(button != "no");
            }
            _ => {}
        }
    }

    /// `Choose another file` of a Send's question, for the `index`-th file.
    pub(super) fn pick_for_send(&self, tab: u64, index: usize) {
        let token = self.number();
        self.state.borrow_mut().picking = Some((token, Pick::File { tab, index }));
        self.services
            .desktop
            .choose_file(token, FileRequest::default(), self.ui.window());
    }

    pub(crate) fn close_dialog(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.dialog = Dialog::None;
            // a save form that is given up no longer closes its tab
            for tab in &mut state.tabs {
                tab.close_after_save = false;
            }
        }
        self.ui.invoke_hold_keyboard();
        self.next_question();
    }
}

/// The stored secrets whose value is in the URL, a header or the body, in any encoding. A short
/// captured value is found in any text, so it is looked for only in the parts that a followed
/// variable or a secret went into, never in the address.
pub(super) fn carried(refs: &[SecretRef], wire: &Wire, bearer: Option<&str>) -> Vec<SecretRef> {
    let mut all = wire.url.full().expose().to_owned();
    // only what was built from a value that is followed
    let mut built = String::new();
    let mut add = |part: &mask::Marked, followed: bool| {
        all.push('\n');
        all.push_str(part.expose());
        if followed || part.has_secret() {
            built.push('\n');
            built.push_str(part.expose());
        }
    };
    for header in &wire.headers {
        add(&header.name, header.is_tracked());
        add(&header.value, header.is_tracked());
    }
    let followed = wire.body_is_tracked();
    match &wire.body {
        WireBody::Text(body) => add(body, followed),
        WireBody::Multipart(parts) => {
            for part in parts {
                add(&part.name, followed);
                if let Some(content_type) = &part.content_type {
                    add(content_type, followed);
                }
                match &part.value {
                    PartValue::Text(value) | PartValue::File(value) => add(value, followed),
                }
            }
        }
        WireBody::File { path } => add(path, followed),
        WireBody::None => {}
    }
    refs.iter()
        .filter(|used| {
            // the stored record is not what travels
            if matches!(used.name, SecretName::Token(_)) {
                return wire
                    .headers
                    .iter()
                    .any(|header| Some(header.value.expose()) == bearer);
            }
            let Some(value) = used.value.as_deref() else {
                return false;
            };
            let short = used.is_captured() && value.chars().count() < MIN_SEARCHED;
            let mut forms = mask::Secrets::default();
            forms.add(value);
            forms.mark(if short { &built } else { &all }).has_secret()
        })
        .cloned()
        .collect()
}
