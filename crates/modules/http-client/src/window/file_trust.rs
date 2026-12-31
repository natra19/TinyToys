//! The files of a Send: each is opened and judged off the UI thread, and every one the user has
//! not allowed is asked about in one question, inside the collection folder too. An answer
//! counts for that file and host; a file picked here counts for the request it was picked for.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tt_http::store::RelPath;
use tt_http::store::local::Secrets;
use tt_http::store::trust::CollectionKey;

use super::Inner;
use super::asking::{Ask, Outgoing, Question};
use super::file_rows::{MAX_ASKED, file_rows, too_many_files};
use super::trusting::{UNSAVED, body_refusal};
use crate::request::prepare::{Prepared, origin_text};
use crate::trust;
use crate::trust::files::{Gate, gate};

/// How `secrets.bin` and `chosen_files` hold a file together with what it was allowed for.
/// No path holds `|`.
///
/// A picked file: `path|request:<file>` (stored), `path|tab:<key>`, or `path|unsaved` for all
/// tabs without a collection; after its first send the same with `|<origin>`, and it counts
/// there only. An answer `Send the file`: `path|host:<origin>`, or `path|unsaved-host:<origin>`
/// when it was given in a tab without a collection.
fn pass(path: &Path, what: &str) -> PathBuf {
    PathBuf::from(format!("{}|{what}", path.to_string_lossy()))
}

const UNSAVED_PICK: &str = "unsaved";

/// What a tab may send without a question.
#[derive(Clone)]
pub(super) struct Permits {
    key: Option<CollectionKey>,
    in_collection: bool,
    /// The request's file, and the tab: what a picked file counts for.
    request: Option<String>,
    tab: String,
    chosen: BTreeSet<PathBuf>,
}

impl Permits {
    /// `origin` is where the request goes; `None` asks only whether it was picked.
    pub(super) fn allows(&self, secrets: &Secrets, path: &Path, origin: Option<&str>) -> bool {
        let stored = |pass: &PathBuf| {
            self.key
                .as_ref()
                .is_some_and(|key| secrets.allows_file(key, pass))
        };
        let picked = |what: &str| {
            let unbound = pass(path, what);
            if self.chosen.contains(&unbound) || stored(&unbound) {
                return true;
            }
            match origin {
                Some(origin) => {
                    let bound = pass(path, &format!("{what}|{origin}"));
                    self.chosen.contains(&bound) || stored(&bound)
                }
                None => {
                    let start = format!("{}|", unbound.to_string_lossy());
                    let bound = |held: &PathBuf| held.to_string_lossy().starts_with(&start);
                    self.chosen.iter().any(bound)
                        || self
                            .key
                            .as_ref()
                            .is_some_and(|key| secrets.allows_file_starting(key, &unbound))
                }
            }
        };
        let answered = |kind: &str| {
            origin.is_some_and(|origin| {
                let answer = pass(path, &format!("{kind}:{origin}"));
                self.chosen.contains(&answer) || stored(&answer)
            })
        };
        if !self.in_collection {
            return picked(UNSAVED_PICK) || answered("unsaved-host");
        }
        picked(&self.tab) || self.request.as_deref().is_some_and(picked) || answered("host")
    }
}

impl Inner {
    pub(super) fn permits(&self, tab: u64) -> Permits {
        let (root, request, chosen) = {
            let mut state = self.state.borrow_mut();
            let chosen = state.chosen_files.clone();
            let draft = state.by_key(tab).map(|session| &session.draft);
            (
                draft.and_then(|draft| draft.collection.clone()),
                draft.and_then(|draft| draft.path.as_ref().map(ToString::to_string)),
                chosen,
            )
        };
        let key = root
            .as_ref()
            .and_then(|root| self.state.borrow().books.get(root)?.key());
        Permits {
            key,
            in_collection: root.is_some(),
            request: request.map(|path| format!("request:{path}")),
            tab: format!("tab:{tab}"),
            chosen,
        }
    }

    /// The user picked the final path `path` for `tab`.
    pub(super) fn remember_pick(&self, tab: u64, path: &Path) {
        let permits = self.permits(tab);
        if !permits.in_collection {
            self.state
                .borrow_mut()
                .chosen_files
                .insert(pass(path, UNSAVED_PICK));
            return;
        }
        self.state
            .borrow_mut()
            .chosen_files
            .insert(pass(path, &permits.tab));
        if let (Some(key), Some(request)) = (&permits.key, &permits.request) {
            self.local
                .lock()
                .secrets
                .allow_file(key, &pass(path, request));
            self.save_local();
        }
    }

    /// The request of `tab` is about to leave: a pick that was never sent counts from now on
    /// only for this origin.
    pub(super) fn bind_picks(&self, tab: u64, prepared: &Prepared) {
        if prepared.files.is_empty() {
            return;
        }
        let permits = self.permits(tab);
        let origin = origin_text(&prepared.wire.url.origin());
        let whats: Vec<&str> = if permits.in_collection {
            [Some(permits.tab.as_str()), permits.request.as_deref()]
                .into_iter()
                .flatten()
                .collect()
        } else {
            vec![UNSAVED_PICK]
        };
        let mut stored_changed = false;
        for ready in &prepared.files {
            for what in &whats {
                let unbound = pass(&ready.path, what);
                let bound = pass(&ready.path, &format!("{what}|{origin}"));
                {
                    let mut state = self.state.borrow_mut();
                    if state.chosen_files.remove(&unbound) {
                        state.chosen_files.insert(bound.clone());
                    }
                }
                if let Some(key) = &permits.key {
                    let mut local = self.local.lock();
                    if local.secrets.allows_file(key, &unbound) {
                        local.secrets.disallow_file(key, &unbound);
                        local.secrets.allow_file(key, &bound);
                        stored_changed = true;
                    }
                }
            }
        }
        if stored_changed {
            self.save_local();
        }
    }

    /// A request, or a folder of them, was deleted: what was picked for it is forgotten.
    pub(super) fn forget_request_files(&self, root: &Path, rel: &RelPath) {
        let Some(key) = self.key_of(root) else { return };
        let dropped = self.local.lock().secrets.drop_request_files(&key, rel);
        if dropped {
            self.save_local();
        }
    }

    /// The answer `Send the file`: these may go to `origin` again without a question.
    fn remember_sent(&self, tab: u64, paths: &[PathBuf], origin: &str) {
        let permits = self.permits(tab);
        match &permits.key {
            Some(key) => {
                let mut local = self.local.lock();
                for path in paths {
                    local
                        .secrets
                        .allow_file(key, &pass(path, &format!("host:{origin}")));
                }
                drop(local);
                self.save_local();
            }
            None => {
                // a collection without an id keeps the answer until the window closes
                let kind = if permits.in_collection {
                    "host"
                } else {
                    "unsaved-host"
                };
                let mut state = self.state.borrow_mut();
                state.chosen_files.extend(
                    paths
                        .iter()
                        .map(|path| pass(path, &format!("{kind}:{origin}"))),
                );
            }
        }
    }

    /// Opens the body files off the UI thread, then goes on to the question about them and to
    /// the secrets.
    pub(crate) fn gate(&self, outgoing: Outgoing) {
        let next = outgoing.prepared.files.len();
        if next >= outgoing.prepared.body_files.len() {
            self.files_opened(outgoing, Vec::new());
            return;
        }
        let root = self.collection_of(outgoing.tab).map(|(root, _)| root);
        let permits = self.permits(outgoing.tab);
        let origin = origin_text(&outgoing.prepared.wire.url.origin());
        let written: Vec<String> = outgoing.prepared.body_files[next..].to_vec();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let allowed = |path: &Path| {
                    permits.allows(&shared.lock().secrets, path, Some(origin.as_str()))
                };
                let mut opened = Vec::new();
                let mut unasked = Vec::new();
                let mut stopped = None;
                for written in &written {
                    match gate(root.as_deref(), written, &allowed) {
                        Gate::Send(ready) => opened.push(ready),
                        Gate::Ask(ready) => {
                            unasked.push(ready.path.clone());
                            opened.push(ready);
                        }
                        other => {
                            stopped = Some(other);
                            break;
                        }
                    }
                }
                (opened, unasked, stopped, outgoing)
            },
            |window, (opened, unasked, stopped, mut outgoing)| {
                outgoing.prepared.files.extend(opened);
                match stopped {
                    None => window.files_opened(outgoing, unasked),
                    Some(stopped) => window.file_refused(stopped, outgoing),
                }
            },
        );
        self.services.desktop.disk(job);
    }

    fn file_refused(&self, stopped: Gate, outgoing: Outgoing) {
        match stopped {
            Gate::Network => {
                let index = outgoing.prepared.files.len();
                self.put_question(Question {
                    title: "Choose the file yourself".to_owned(),
                    rows: Vec::new(),
                    text: "This request points to a network location. Choose the file yourself."
                        .to_owned(),
                    buttons: vec![("choose", "Choose another file"), ("no", "Don't send")],
                    ask: Ask::File {
                        outgoing,
                        index,
                        unasked: Vec::new(),
                    },
                });
            }
            Gate::Refused(reason) => {
                if let Some(tab) = self.state.borrow_mut().by_key(outgoing.tab) {
                    tab.say(reason, true);
                }
            }
            Gate::Send(_) | Gate::Ask(_) => {}
        }
        self.sync();
    }

    /// Every file is open: the size is checked, then the question about the files, if any.
    fn files_opened(&self, outgoing: Outgoing, unasked: Vec<PathBuf>) {
        // told before anything leaves, a token request included in the send too
        let lengths: Vec<u64> = outgoing.prepared.files.iter().map(|f| f.length).collect();
        if let Some(reason) = body_refusal(&outgoing.prepared.wire, &lengths) {
            if let Some(tab) = self.state.borrow_mut().by_key(outgoing.tab) {
                tab.say(reason, true);
            }
            self.sync();
            return;
        }
        if unasked.is_empty() {
            self.check_trust(outgoing);
            return;
        }
        if unasked.len() > MAX_ASKED {
            self.tell(outgoing.tab, too_many_files(unasked.len()));
            self.sync();
            return;
        }
        let book = self.collection_of(outgoing.tab);
        let root = book.as_ref().map(|(root, _)| root.clone());
        let collection = book.map(|(_, name)| name);
        let whose = if collection.is_some() {
            "collection"
        } else {
            "request"
        };
        let url = &outgoing.prepared.wire.url;
        let host = trust::origin_shown(&url.origin(), &url.authority().masked());
        let files = file_rows(&unasked, root.as_deref());
        let count = files.len();
        let many = count > 1;
        let title = if many {
            format!("Let this {whose} read {count} files?")
        } else {
            format!("Let this {whose} read a file?")
        };
        let mut buttons = vec![(
            "send-file",
            if many {
                "Send the files"
            } else {
                "Send the file"
            },
        )];
        let index = outgoing
            .prepared
            .files
            .iter()
            .position(|ready| ready.path == unasked[0])
            .unwrap_or(0);
        if !many {
            buttons.push(("choose", "Choose another file"));
        }
        buttons.push(("no", "Don't send"));
        let mut rows = vec![
            (
                "Collection",
                collection.unwrap_or_else(|| UNSAVED.to_owned()),
            ),
            ("Host", host),
        ];
        rows.extend(files);
        self.put_question(Question {
            title,
            rows,
            text: "File content is sent with the request. You are asked once per file and \
                   host. Nothing has been sent."
                .to_owned(),
            buttons,
            ask: Ask::File {
                outgoing,
                index,
                unasked,
            },
        });
        self.sync();
    }

    pub(crate) fn answer_file(
        &self,
        mut outgoing: Outgoing,
        index: usize,
        unasked: Vec<PathBuf>,
        button: &str,
    ) {
        match button {
            "send-file" if !unasked.is_empty() => {
                let origin = origin_text(&outgoing.prepared.wire.url.origin());
                self.remember_sent(outgoing.tab, &unasked, &origin);
                self.check_trust(outgoing);
            }
            "choose" => {
                outgoing.prepared.files.truncate(index);
                self.pick_for_send(outgoing.tab, index);
            }
            _ => {}
        }
    }
}
