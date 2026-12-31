//! The app's questions and small forms: what they hold and how they are shown one at a time.

use crate::ui::HttpData;
use slint::ComponentHandle;
use std::path::PathBuf;
use std::sync::mpsc;

use tt_http::assemble::Origin;
use tt_http::model::Request;
use tt_http::store::RelPath;
use tt_http::store::local::SecretName;

use super::Inner;
use super::state::Dialog;
use crate::collections::Target;
use crate::request::prepare::Prepared;
use crate::trust::{SecretRef, text};

/// A request on its way: which tab it is for and what history will keep.
pub(crate) struct Outgoing {
    pub(crate) tab: u64,
    pub(crate) request: Request,
    pub(crate) prepared: Box<Prepared>,
    /// The token request that has to be made first; the Send starts again after it.
    pub(crate) refresh: Option<Box<super::oauth::TokenTask>>,
}

/// What waits for an answer about unsaved changes.
#[derive(Clone)]
pub(crate) enum After {
    CloseWindow,
    CloseCollection(PathBuf),
}

/// What a question decides.
pub(crate) enum Ask {
    /// `Save the environment's changes?`
    Unsaved(After),
    UnsavedSettings(After),
    SettingsConflict,
    /// `Save` before the tab closes.
    CloseTab {
        tab: u64,
    },
    /// `Send a secret to a new host?`
    Host {
        outgoing: Outgoing,
        ask: Vec<SecretRef>,
        bind: Vec<SecretRef>,
        origin: Origin,
    },
    /// The same, for a redirect whose request thread waits.
    Redirect {
        tab: u64,
        ask: Vec<SecretRef>,
        origin: Origin,
        answer: mpsc::Sender<bool>,
    },
    /// `Send a secret to a new host?` of a sign-in.
    Token {
        task: Box<super::oauth::TokenTask>,
        ask: Vec<SecretRef>,
        bind: Vec<SecretRef>,
        origin: Origin,
    },
    /// `Let this collection read a file?`, or a path that is never opened.
    File {
        outgoing: Outgoing,
        /// Which file of the body `Choose another file` replaces.
        index: usize,
        /// The files the question names.
        unasked: Vec<std::path::PathBuf>,
    },
    Conflict {
        tab: u64,
    },
    Removed {
        tab: u64,
    },
    /// The environment on disk is not what was read; these edits were not written.
    EnvironmentConflict(Box<crate::environments::editor::Editor>),
    DeleteShared(String),
    /// `Send with a missing value?`
    Missing {
        name: String,
    },
    Delete {
        target: Target,
        permanently: bool,
    },
    Adopt {
        root: PathBuf,
        old: String,
    },
}

impl Ask {
    /// The tab whose request waits for the answer.
    fn waiting_tab(&self) -> Option<u64> {
        match self {
            Self::Redirect { tab, .. } => Some(*tab),
            Self::Token { task, .. } => Some(task.tab),
            _ => None,
        }
    }
}

pub(crate) struct Question {
    pub(crate) ask: Ask,
    pub(crate) title: String,
    /// Labelled values that someone else may have written, one to a line.
    pub(crate) rows: Vec<(&'static str, String)>,
    /// The app's own words.
    pub(crate) text: String,
    /// The last one is the safe one and has the keyboard.
    pub(crate) buttons: Vec<(&'static str, &'static str)>,
}

/// What a Windows file or folder dialog was opened for.
pub(crate) enum Pick {
    Collection,
    /// The file or folder to import.
    Source,
    /// Where the imported collection is made.
    SaveIn,
    /// `Locate` for a collection that is not there.
    Locate(String),
    /// The body file `index` of the tab, counted over the files that are sent. `resend`
    /// after a question.
    File {
        tab: u64,
        index: usize,
    },
    /// A file for a row of the multipart table, or for the file body.
    Row {
        tab: u64,
        row: Option<usize>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Place {
    Folder(PathBuf, RelPath),
    Variable(tt_http::vars::Origin),
    /// Where a new environment is used.
    ThisCollection,
    AllCollections,
    /// Of `Define`: in an environment that is still to be made.
    NewEnvironment,
    /// A client certificate by its thumbprint.
    Certificate(String),
}

pub(crate) enum FormKind {
    Save {
        tab: u64,
    },
    NewCollection,
    Rename(Target),
    NewFolder(PathBuf, RelPath),
    Move(Target),
    NewEnvironment {
        /// The collection of the request, if it has one.
        root: Option<PathBuf>,
        first: Option<super::env_shared::FirstVariable>,
    },
    RenameShared(String),
    Define {
        name: String,
    },
    /// `Choose certificate` for one origin of a tab.
    Certificate {
        tab: u64,
        origin: String,
    },
    /// `Save as variable` of a response.
    UseValue {
        tab: u64,
        path: String,
    },
}

pub(crate) struct Form {
    pub(crate) kind: FormKind,
    pub(crate) title: &'static str,
    /// The label of the text field; `None` for a form without one.
    pub(crate) field: Option<&'static str>,
    pub(crate) value: String,
    /// Label and what it stands for.
    pub(crate) choices: Vec<(String, Place)>,
    /// Shown above two choices, which are then side by side.
    pub(crate) choices_label: &'static str,
    pub(crate) chosen: usize,
    /// Label and state of the checkbox.
    pub(crate) check: Option<(&'static str, bool)>,
    /// And of a second one.
    pub(crate) second: Option<(&'static str, bool)>,
    pub(crate) note: String,
    /// Above the text field.
    pub(crate) lead: String,
    pub(crate) primary: &'static str,
    /// Why it was not done.
    pub(crate) error: String,
}

impl Form {
    pub(crate) fn new(kind: FormKind, title: &'static str, primary: &'static str) -> Self {
        Self {
            kind,
            title,
            field: None,
            value: String::new(),
            choices: Vec::new(),
            choices_label: "",
            chosen: 0,
            check: None,
            second: None,
            note: String::new(),
            lead: String::new(),
            primary,
            error: String::new(),
        }
    }
}

/// The most names a question lists.
const LISTED: usize = 4;

pub(crate) fn listed(items: impl Iterator<Item = String>) -> String {
    let mut items: Vec<String> = items.collect();
    items.dedup();
    let more = items.len().saturating_sub(LISTED);
    items.truncate(LISTED);
    let mut line = items.join(", ");
    if more > 0 {
        line.push_str(&format!(" and {more} more"));
    }
    line
}

/// Every name: what a button grants is never summed up.
pub(crate) fn named(refs: &[SecretRef]) -> String {
    let mut names: Vec<String> = refs.iter().map(|r| text::name(&r.label)).collect();
    names.sort();
    names.dedup();
    names.join(", ")
}

/// As a browser shows an origin: the default port of the scheme is left out.
pub(crate) fn without_default_port(origin: &str) -> &str {
    let port = if origin.starts_with("https://") {
        ":443"
    } else {
        ":80"
    };
    origin.strip_suffix(port).unwrap_or(origin)
}

/// The secrets by name; a captured value also with where it was read, since its name is the
/// collection author's choice.
fn asked_rows(others: &[SecretRef], captured: &[&SecretRef]) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    if !others.is_empty() {
        rows.push(("Secret", named(others)));
    }
    let mut seen: Vec<&SecretName> = Vec::new();
    for used in captured {
        if seen.contains(&&used.name) {
            continue;
        }
        seen.push(&used.name);
        let server = used.server.as_deref().map_or_else(
            || "an unknown server".to_owned(),
            |server| text::host(without_default_port(server)),
        );
        let from = used
            .from
            .as_deref()
            .map_or_else(|| "a response".to_owned(), |from| text::shown(from, 120));
        rows.push(("Value", text::name(&used.label)));
        rows.push(("Captured from", format!("{from} · {server}")));
    }
    rows
}

pub(crate) fn host_question(
    ask: Ask,
    refs: &[SecretRef],
    collection: &str,
    new_host: String,
    used_before: &[String],
    note: &str,
) -> Question {
    let captured: Vec<&SecretRef> = refs.iter().filter(|used| used.is_captured()).collect();
    let others: Vec<SecretRef> = refs
        .iter()
        .filter(|used| !used.is_captured())
        .cloned()
        .collect();
    let before = if used_before.is_empty() {
        "none".to_owned()
    } else {
        listed(
            used_before
                .iter()
                .map(|origin| text::host(without_default_port(origin))),
        )
    };
    Question {
        ask,
        title: if others.is_empty() && !captured.is_empty() {
            "Send a captured value to a new host?".to_owned()
        } else {
            "Send a secret to a new host?".to_owned()
        },
        rows: asked_rows(&others, &captured)
            .into_iter()
            .chain([
                ("Collection", collection.to_owned()),
                ("New host", new_host),
                ("Used before", before),
            ])
            .collect(),
        text: format!("If you got this collection from someone else, check the URL first. {note}"),
        buttons: vec![
            ("always", "Always allow this host"),
            ("once", "Send once"),
            ("no", "Don't send"),
        ],
    }
}

impl Inner {
    /// Shows a question now, or after the dialog that is open.
    pub(crate) fn put_question(&self, question: Question) {
        let mut state = self.state.borrow_mut();
        if matches!(state.dialog, Dialog::None) {
            state.dialog = Dialog::Question(question);
            drop(state);
            self.new_sheet();
        } else {
            state.questions.push_back(question);
        }
    }

    /// A question that replaces another one gets its own sheet, with the safe button focused.
    fn new_sheet(&self) {
        let data = self.ui.global::<HttpData<'_>>();
        data.set_q_serial((data.get_q_serial() + 1) % 1000);
    }

    /// A form opened from another one gets its own sheet, with its field focused.
    pub(crate) fn next_form(&self) {
        let data = self.ui.global::<HttpData<'_>>();
        data.set_f_serial((data.get_f_serial() + 1) % 1000);
    }

    /// The next question that waited, once the dialog is free.
    pub(crate) fn next_question(&self) {
        let mut state = self.state.borrow_mut();
        if matches!(state.dialog, Dialog::None)
            && let Some(question) = state.questions.pop_front()
        {
            state.dialog = Dialog::Question(question);
            drop(state);
            self.new_sheet();
        }
    }

    /// Forgets the questions of a request that is cancelled; its thread is let go.
    pub(crate) fn drop_questions(&self, tab: u64) {
        {
            let mut state = self.state.borrow_mut();
            state.questions.retain(|q| q.ask.waiting_tab() != Some(tab));
            if matches!(&state.dialog, Dialog::Question(q) if q.ask.waiting_tab() == Some(tab)) {
                state.dialog = Dialog::None;
            }
        }
        self.next_question();
    }
}
