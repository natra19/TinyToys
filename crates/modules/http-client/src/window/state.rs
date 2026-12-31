//! What the window holds. One `RefCell` around all of it; nothing calls out while it is borrowed.

use super::forget::Forget;
use crate::collections::drag::Drag;
use crate::settings::Settings;
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use tt_http::store::local::HistoryEntry;
use tt_win::http::{Cancel, Phase};

use super::cookies_view::CookieView;
use crate::collections::{Books, Target};
use crate::environments::editor::Editor;
use crate::jobs::stream::Watch;
use crate::jobs::timeline::Trace;
use crate::request::Draft;
use crate::request::body::Spare;
use crate::request::edit::AuthSpare;
use crate::response::Outcome;
use crate::response::errors::ErrorView;
use crate::response::find::Hit;
use crate::viewer::Document;
use crate::window::asking::{Form, Pick, Question};

/// A token being fetched for a tab.
pub(crate) struct SignIn {
    pub(crate) job: u64,
    pub(crate) cancel: Cancel,
    /// Stops the wait for the browser.
    pub(crate) listener: Option<tt_http::auth::loopback::Canceller>,
    /// Part of a Send: the tab is running.
    pub(crate) refresh: bool,
}

impl SignIn {
    pub(crate) fn stop(&self) {
        self.cancel.cancel();
        if let Some(listener) = &self.listener {
            listener.cancel();
        }
    }
}

pub(crate) struct Waiting {
    pub(crate) job: u64,
    pub(crate) cancel: Cancel,
    pub(crate) phase: Option<Phase>,
    pub(crate) received: u64,
    pub(crate) since: Instant,
    pub(crate) host: String,
    /// `Stop` and the live view, for an event stream.
    pub(crate) watch: Watch,
}

#[derive(Default)]
pub(crate) enum Response {
    #[default]
    NotSent,
    Waiting(Waiting),
    Done(Arc<Outcome>),
    Failed(Arc<ErrorView>),
    Cancelled,
}

/// The tab strip of the response.
pub(crate) const RES_BODY: usize = 0;
pub(crate) const RES_HEADERS: usize = 1;
pub(crate) const RES_COOKIES: usize = 2;
pub(crate) const RES_TIMELINE: usize = 4;

/// How the body of a response is shown.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum View {
    #[default]
    Pretty,
    Raw,
    Preview,
}

/// The preview of an image response.
#[derive(Default)]
pub(crate) struct Picture {
    pub(crate) image: slint::Image,
    /// Of the response's own pixels.
    pub(crate) size: (u32, u32),
    /// `PNG`, `JPEG`, …
    pub(crate) kind: String,
    /// Why there is no picture.
    pub(crate) note: String,
}

/// One request tab while the window is open.
#[derive(Default)]
pub(crate) struct Session {
    /// Never used twice, so that a late answer finds its own tab or none.
    pub(crate) key: u64,
    pub(crate) draft: Draft,
    /// What another body kind held, to come back.
    pub(crate) spare: Spare,
    /// A sign-in of this tab that waits for a server or the browser.
    pub(crate) signing: Option<SignIn>,
    /// Size or problem of the files of the body, by the path as written.
    pub(crate) file_notes: std::collections::HashMap<String, String>,
    pub(crate) section: usize,
    pub(crate) res_tab: usize,
    pub(crate) view: View,
    pub(crate) response: Response,
    /// Where the shown response's captures were kept: the collection's key and environment.
    /// `None` once that environment is deleted.
    pub(crate) holder: Option<(tt_http::store::trust::CollectionKey, String)>,
    /// The environment of the last Send by name, as `Save as variable` says it.
    pub(crate) sent_using: String,
    /// The line under the URL, and whether it is a warning.
    pub(crate) message: String,
    pub(crate) warning: bool,
    pub(crate) show_auto: bool,
    pub(crate) revealed: bool,
    /// The timeout and proxy address as typed.
    pub(crate) timeout_text: Option<String>,
    pub(crate) body_status: String,
    /// Raised by each new response, so that the viewer is built again.
    pub(crate) serial: u64,
    /// The timeline of the last Send, and that of a token being renewed for the next one.
    /// Undo and redo of the body editors, by body kind and editor.
    pub(crate) typing: std::collections::HashMap<String, crate::request::undo::History>,
    pub(crate) trace: Option<Trace>,
    pub(crate) renewal: Option<Trace>,
    pub(crate) cookie_view: CookieView,
    pub(crate) auth_spare: AuthSpare,
    /// The file as last read: what the tab's edits are measured against.
    pub(crate) base: Option<tt_http::model::Request>,
    /// The file is not what the tab read.
    pub(crate) disk: DiskNote,
    /// The file is of a newer format: shown and sent, never written.
    pub(crate) newer: Option<u32>,
    /// The file is being written; `save_again`: `Ctrl+S` came meanwhile.
    pub(crate) saving: bool,
    pub(crate) save_again: bool,
    /// The tab closes once it is saved.
    pub(crate) close_after_save: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum DiskNote {
    #[default]
    Same,
    /// Changed on disk while the tab has edits.
    Changed,
    Removed,
}

impl Session {
    pub(crate) fn new(key: u64, draft: Draft) -> Self {
        Self {
            key,
            draft,
            holder: None,
            ..Self::default()
        }
    }

    pub(crate) fn say(&mut self, message: impl Into<String>, warning: bool) {
        self.message = message.into();
        self.warning = warning;
    }

    pub(crate) fn running(&self) -> bool {
        matches!(self.response, Response::Waiting(_))
            || self.signing.as_ref().is_some_and(|s| s.refresh)
    }

    /// Running, or waiting for a sign-in: not to be replaced by another request.
    pub(crate) fn busy(&self) -> bool {
        self.running() || self.signing.is_some()
    }

    pub(crate) fn outcome(&self) -> Option<&Arc<Outcome>> {
        match &self.response {
            Response::Done(outcome) => Some(outcome),
            _ => None,
        }
    }
}

#[derive(Default)]
#[expect(clippy::large_enum_variant, reason = "there is one dialog")]
pub(crate) enum Dialog {
    #[default]
    None,
    ClearHistory,
    Curl(CurlDialog),
    Method(String),
    Card {
        title: String,
        lines: Vec<String>,
    },
    /// A question of the app with its buttons; the last one is the safe one.
    Question(Question),
    /// A small form: save, move, rename, new, define.
    Form(Form),
    Cookies(Box<super::cookie_paste::CookiePaste>),
    Import(Box<super::importing::ImportForm>),
    Report(Box<super::importing::ReportForm>),
    Export(Box<super::exporting::ExportForm>),
}

#[derive(Default)]
pub(crate) struct CurlDialog {
    pub(crate) shell: usize,
    pub(crate) secrets: bool,
    /// The command for the clipboard, and the preview with secrets hidden.
    pub(crate) text: String,
    pub(crate) shown: String,
    pub(crate) warning: String,
    /// Kept out of clipboard history.
    pub(crate) private: bool,
}

/// The text in the viewer, kept to search it again.
pub(crate) struct Rendered {
    pub(crate) key: (u64, u64, usize, bool),
    pub(crate) document: Option<Document>,
    pub(crate) note: String,
    pub(crate) hits: Arc<Vec<Hit>>,
    pub(crate) more: bool,
    pub(crate) current: usize,
}

#[derive(Default)]
pub(crate) struct Find {
    pub(crate) open: bool,
    pub(crate) text: String,
    pub(crate) serial: i32,
}

#[derive(Default)]
pub(crate) struct History {
    pub(crate) open: bool,
    pub(crate) entries: Vec<HistoryEntry>,
    pub(crate) filter: String,
    pub(crate) selected: usize,
}

/// What a clipboard read was asked for.
pub(crate) struct Paste {
    pub(crate) token: u64,
    pub(crate) tab: u64,
    pub(crate) field: String,
    pub(crate) text: String,
    pub(crate) anchor: usize,
    pub(crate) caret: usize,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) tabs: Vec<Session>,
    pub(crate) active: usize,
    /// The stored tabs were read; until then nothing is written over them.
    pub(crate) loaded: bool,
    /// Refused tabs could not be set aside: the stored list is left as it is.
    pub(crate) tabs_blocked: bool,
    keys: u64,
    pub(crate) dialog: Dialog,
    pub(crate) find: Find,
    pub(crate) rendered: Option<Rendered>,
    pub(crate) history: History,
    /// The stream the viewer shows: tab, version and when.
    pub(crate) stream_shown: Option<(u64, u64, Instant)>,
    /// The decoded picture of the response: tab and serial, and the picture.
    pub(crate) picture: Option<((u64, u64), Picture)>,
    /// Labels of the client certificates seen, by thumbprint.
    pub(crate) certificate_names: std::collections::HashMap<String, String>,
    pub(crate) paste: Option<Paste>,
    /// The body to save once the save dialog answers.
    pub(crate) saving: Option<(u64, Arc<Outcome>)>,
    /// The import report to save once the save dialog answers.
    pub(crate) report_saving: Option<(u64, String)>,
    pub(crate) narrow: bool,
    pub(crate) drawer_open: bool,
    pub(crate) pane: usize,
    pub(crate) url_focus: i32,
    pub(crate) books: Books,
    /// Questions that wait for the dialog to be free.
    pub(crate) questions: VecDeque<Question>,
    /// The environments view, while it is shown.
    pub(crate) env: Option<Editor>,
    /// The collection the environments view and the picker work on.
    pub(crate) env_root: Option<PathBuf>,
    pub(crate) env_open: bool,
    /// Writes of environment files on their way.
    pub(crate) env_writing: u32,
    /// The last write of the shown environment did not happen.
    pub(crate) env_failed: bool,
    /// The variables offered for a field.
    pub(crate) completion: Option<super::completing::Completion>,
    /// What the environment being made starts with.
    pub(crate) first_variable: Option<super::env_shared::FirstVariable>,
    /// The settings of a collection or folder, kept while they have changes.
    pub(crate) settings: Option<Settings>,
    pub(crate) settings_open: bool,
    pub(crate) settings_saving: bool,
    pub(crate) settings_queued: bool,
    /// A row of the tree being dragged.
    pub(crate) drag: Option<Drag>,
    /// Asked for before the local files were read; done once they are.
    pub(crate) forget_later: Vec<Forget>,
    pub(crate) variable: Option<VarCard>,
    /// The caret of the URL field, in bytes.
    pub(crate) caret: usize,
    pub(crate) menu: Option<Target>,
    /// What a file or folder dialog of Windows was opened for.
    pub(crate) picking: Option<(u64, Pick)>,
    /// Files the user chose or allowed while the window is open; see `file_trust`.
    pub(crate) chosen_files: BTreeSet<PathBuf>,
}

impl State {
    pub(crate) fn next_key(&mut self) -> u64 {
        self.keys += 1;
        self.keys
    }

    pub(crate) fn tab(&mut self) -> &mut Session {
        // there is always one
        let last = self.tabs.len().saturating_sub(1);
        &mut self.tabs[self.active.min(last)]
    }

    pub(crate) fn current(&self) -> &Session {
        &self.tabs[self.active.min(self.tabs.len().saturating_sub(1))]
    }

    pub(crate) fn by_key(&mut self, key: u64) -> Option<&mut Session> {
        self.tabs.iter_mut().find(|tab| tab.key == key)
    }

    pub(crate) fn running(&self) -> usize {
        self.tabs.iter().filter(|tab| tab.running()).count()
    }
}

/// The variable card.
pub(crate) struct VarCard {
    pub(crate) name: String,
    pub(crate) lines: Vec<String>,
    pub(crate) value: Option<String>,
    pub(crate) secret: bool,
    pub(crate) editable: Option<tt_http::vars::Origin>,
}
