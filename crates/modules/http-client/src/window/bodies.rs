//! The files of a body: choosing them on this PC and telling their size. Only
//! `trust::files::gate` opens a path that was written.

use std::path::{Path, PathBuf};

use slint::ComponentHandle;
use tt_http::model::{Body, FieldValue};
use tt_http::store::trust::{Reference, classify_reference, is_inside};
use tt_win::file_dialog::Request as FileRequest;

use super::Inner;
use super::asking::Pick;
use crate::request::body;
use crate::response::size_text;
use crate::trust::files::{Gate, gate};

/// The paths a body names, as written.
pub(crate) fn written_files(body: &Body) -> Vec<String> {
    match body {
        Body::File { file, .. } => vec![file.clone()],
        _ => body::fields(body)
            .iter()
            .filter_map(|f| match &f.value {
                FieldValue::File(path) => Some(path.clone()),
                FieldValue::Text(_) => None,
            })
            .collect(),
    }
}

/// `path` as the file of a request should say it: relative inside its collection.
fn written_as(root: Option<&Path>, path: &Path) -> String {
    let plain = |path: &Path| {
        let text = path.to_string_lossy().into_owned();
        match text.strip_prefix(r"\\?\") {
            Some(rest) if !rest.starts_with("UNC\\") => rest.to_owned(),
            _ => text,
        }
    };
    match root.filter(|root| is_inside(root, path)) {
        Some(root) => match Path::new(&plain(path)).strip_prefix(plain(root)) {
            Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
            Err(_) => plain(path),
        },
        None => plain(path),
    }
}

/// What a row says beside its path. Nothing is opened that could not be sent without a
/// question: a path outside the collection is looked at only once it was chosen here.
fn note(root: Option<&Path>, written: &str, chosen: &dyn Fn(&Path) -> bool) -> String {
    if written.is_empty() || written.contains("{{") {
        return String::new();
    }
    // final paths, which is what was remembered, may carry the long form
    let picked =
        |path: &Path| chosen(path) || chosen(Path::new(&format!(r"\\?\{}", path.display())));
    if root.is_none() && (written.starts_with(r"\\") || written.starts_with("//")) {
        return "network location: choose the file".to_owned();
    }
    let looked_at = match root.map(|root| classify_reference(root, written)) {
        Some(Reference::Inside(_)) => true,
        Some(Reference::Outside(path)) => picked(&path),
        Some(Reference::Network) => return "network location: choose the file".to_owned(),
        Some(Reference::Invalid) => false,
        None => picked(Path::new(written)),
    };
    if !looked_at {
        return "asked about when sent".to_owned();
    }
    match gate(root, written, chosen) {
        Gate::Send(ready) | Gate::Ask(ready) => size_text(ready.length),
        Gate::Network => "network location: choose the file".to_owned(),
        Gate::Refused(_) => "not found".to_owned(),
    }
}

impl Inner {
    fn root_of(&self, tab: u64) -> Option<PathBuf> {
        let mut state = self.state.borrow_mut();
        state.by_key(tab)?.draft.collection.clone()
    }

    /// The row of the `index`-th file a tab sends; `None` in it for the file body.
    pub(crate) fn file_row(&self, tab: u64, index: usize) -> Option<Option<usize>> {
        let mut state = self.state.borrow_mut();
        body::file_row(&state.by_key(tab)?.draft.request.body, index)
    }

    /// `Choose` of a file row or of the file body.
    pub(crate) fn choose_row_file(&self, row: Option<usize>) {
        let token = self.number();
        let tab = self.state.borrow().current().key;
        self.state.borrow_mut().picking = Some((token, Pick::Row { tab, row }));
        self.services
            .desktop
            .choose_file(token, FileRequest::default(), self.ui.window());
    }

    /// The user picked a file on this PC: it is in the request and remembered. `resend`:
    /// after the question of a Send.
    pub(crate) fn file_chosen(&self, tab: u64, row: Option<usize>, path: PathBuf, resend: bool) {
        let root = self.root_of(tab);
        // remembered by the final path, which is what the gate compares
        let job = self.job(
            move || tt_win::final_path::open_local(&path).map(|opened| opened.path),
            move |window, opened| {
                let Ok(final_path) = opened else {
                    if let Some(tab) = window.state.borrow_mut().by_key(tab) {
                        tab.say("Couldn't read that file.", true);
                    }
                    window.sync();
                    return;
                };
                window.remember_pick(tab, &final_path);
                let written = written_as(root.as_deref(), &final_path);
                if let Some(session) = window.state.borrow_mut().by_key(tab) {
                    body::set_file(&mut session.draft.request.body, row, &written);
                    session.draft.unsaved = true;
                    session.draft.preview = false;
                    session.file_notes.clear();
                    if resend {
                        session.say("The file is chosen. Send it again.", false);
                    }
                }
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    /// Looks up, off the UI thread, the files of the shown body that have no note yet.
    pub(crate) fn note_files(&self) {
        let (key, root, wanted) = {
            let mut state = self.state.borrow_mut();
            let tab = state.tab();
            let wanted: Vec<String> = written_files(&tab.draft.request.body)
                .into_iter()
                .filter(|written| !tab.file_notes.contains_key(written))
                .collect();
            for written in &wanted {
                tab.file_notes.insert(written.clone(), String::new());
            }
            (tab.key, tab.draft.collection.clone(), wanted)
        };
        if wanted.is_empty() {
            return;
        }
        let permits = self.permits(key);
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let allowed = |path: &Path| permits.allows(&shared.lock().secrets, path, None);
                wanted
                    .into_iter()
                    .map(|written| {
                        let note = note(root.as_deref(), &written, &allowed);
                        (written, note)
                    })
                    .collect::<Vec<_>>()
            },
            move |window, notes| {
                if let Some(tab) = window.state.borrow_mut().by_key(key) {
                    tab.file_notes.extend(notes);
                }
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }
}
