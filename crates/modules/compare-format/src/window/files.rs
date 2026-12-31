//! Paste, Open file and Save as, and the answers that come back from other threads.

use std::collections::HashMap;
use std::path::PathBuf;

use tt_win::file_dialog::{Filter, Request};

use super::format::Saving;
use super::pane::{PaneId, Source};
use super::{Clip, Inner, Reply, SaveTo};
use crate::text::{self, TextError};
use slint::ComponentHandle;

const PRIVATE: &str = "Private content isn't shown here.";
const EMPTY: &str = "There's no text on the clipboard.";
const UNREAD: &str = "Couldn't read the clipboard. Try again.";
const COPY_FAILED: &str = "Couldn't copy. Try again.";
const COPIED: &str = "Copied";
const OPEN_FAILED: &str = "Couldn't open the file.";
pub(crate) const SAVE_FAILED: &str = "Couldn't save the file.";
const SAVED: &str = "Saved";

/// What was asked for, by its token.
enum Asked {
    Paste(PaneId),
    Open(PaneId),
    Save(Saving),
}

#[derive(Default)]
pub(super) struct Waiting {
    next: u64,
    asked: HashMap<u64, Asked>,
}

impl Inner {
    fn ask(&self, asked: Asked) -> u64 {
        let mut waiting = self.waiting.borrow_mut();
        waiting.next += 1;
        // unique across windows: an old reply finds nothing
        let token = (self.serial << 32) | waiting.next;
        waiting.asked.insert(token, asked);
        token
    }

    fn answered(&self, token: u64) -> Option<Asked> {
        self.waiting.borrow_mut().asked.remove(&token)
    }

    fn dialog_is_up(&self) -> bool {
        let waiting = self.waiting.borrow();
        waiting
            .asked
            .values()
            .any(|a| matches!(a, Asked::Open(_) | Asked::Save(_)))
    }

    pub(super) fn paste(&self, pane: PaneId) {
        let token = self.ask(Asked::Paste(pane));
        self.shell.desktop().read_clipboard(token);
    }

    pub(super) fn open_file(&self, pane: PaneId) {
        if self.dialog_is_up() {
            return;
        }
        let token = self.ask(Asked::Open(pane));
        let known = "*.json;*.jsonc;*.xml;*.svg;*.xaml;*.csproj;*.config;*.yaml;*.yml;*.toml;*.sql";
        let filter = |name: &str, pattern: &str| Filter {
            name: name.to_owned(),
            pattern: pattern.to_owned(),
        };
        let request = Request {
            filters: vec![filter("All files", "*.*"), filter("Text and data", known)],
            ..Request::default()
        };
        self.shell
            .desktop()
            .open_file(token, request, self.ui.window());
    }

    pub(super) fn save_as(&self) {
        if self.dialog_is_up() {
            return;
        }
        let Some((request, saving)) = self.format.save_request() else {
            return;
        };
        let token = self.ask(Asked::Save(saving));
        self.shell
            .desktop()
            .save_file(token, request, self.ui.window());
    }

    pub(super) fn reply(&self, reply: Reply) {
        match reply {
            Reply::JobsDone => {
                self.shell.jobs.drain();
                self.shell.settle();
            }
            Reply::Clipboard { token, clip } => {
                if let Some(Asked::Paste(pane)) = self.answered(token) {
                    self.pasted(pane, clip);
                }
            }
            Reply::Chosen { token, path } => {
                if let (Some(Asked::Open(pane)), Some(path)) = (self.answered(token), path) {
                    self.read(pane, path);
                }
            }
            Reply::Target { token, target } => {
                if let (Some(Asked::Save(saving)), Some(target)) = (self.answered(token), target) {
                    self.write(saving, target);
                }
            }
            Reply::DialogFailed { token, saving } => {
                self.answered(token);
                self.shell
                    .notice(if saving { SAVE_FAILED } else { OPEN_FAILED });
            }
            Reply::Copied(true) => self.shell.toast(COPIED),
            Reply::Copied(false) => self.shell.notice(COPY_FAILED),
            Reply::Saved(true) => self.shell.toast(SAVED),
            Reply::Saved(false) => self.shell.notice(SAVE_FAILED),
        }
    }

    fn pasted(&self, id: PaneId, clip: Clip) {
        let text = match clip {
            Clip::Text(text) => text,
            Clip::Private => return self.shell.notice(PRIVATE),
            Clip::Empty => return self.shell.notice(EMPTY),
            Clip::Failed => return self.shell.notice(UNREAD),
            Clip::TooLarge => return self.shell.notice(TextError::TooLarge.to_string()),
        };
        let Some(pane) = self.pane(id) else { return };
        match pane.paste(&text) {
            Ok(()) => self.replaced(id),
            Err(error) => self.shell.notice(error.to_string()),
        }
    }

    /// Reads and decodes on the worker.
    fn read(&self, id: PaneId, path: PathBuf) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let me = self.me.clone();
        self.shell.submit(
            id.slot(),
            move |_| text::read_file(&path),
            move |read| {
                let Some(inner) = me.upgrade() else { return };
                let read = read.unwrap_or(Err(TextError::Unreadable));
                match (read, inner.pane(id)) {
                    (Ok(decoded), Some(pane)) => {
                        let source = Source {
                            name,
                            encoding: decoded.encoding,
                        };
                        pane.load(decoded.text, source);
                        inner.replaced(id);
                    }
                    (Ok(_), None) => {}
                    (Err(error), _) => inner.shell.notice(error.to_string()),
                }
            },
        );
    }

    /// Encodes and writes on the worker. The answer is a reply, so that it arrives even when
    /// the window has closed meanwhile.
    fn write(&self, saving: Saving, target: Box<dyn SaveTo>) {
        let report = self.shell.desktop().reporter();
        self.shell.desktop().save(Box::new(move || {
            let bytes = text::encode(&saving.text, saving.encoding);
            let written = target
                .write(&bytes)
                .inspect_err(|error| tracing::warn!(kind = %error.kind(), "not saved"));
            report(Reply::Saved(written.is_ok()));
        }));
    }
}
