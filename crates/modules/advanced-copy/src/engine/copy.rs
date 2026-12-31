//! The copy commands: wait for the modifiers, snapshot, Ctrl+C, wait for the clipboard to
//! change, read the text, then write the result or the snapshot back.

use std::time::Duration;

use tt_core::convert::{MAX_TEXT_BYTES, remove_line_breaks};
use tt_win::clipboard::{ClipboardError, Content, Item, Privacy, Retention, Snapshot};

use super::desktop::{Chord, Desktop};
use super::{Engine, Options, SLICE, Unsent, messages};

/// Once the module stops, a copy is waited for at most this long in all.
const STOP_COPY_WAIT: Duration = Duration::from_millis(1000);
/// A source may write more than once: it is done when nothing changed for this long.
const COPY_SETTLE: Duration = Duration::from_millis(30);
const COPY_SETTLE_ROUNDS: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyKind {
    Append,
    NoLineBreaks,
}

impl<D: Desktop> Engine<D> {
    pub(crate) fn copy(&mut self, target: Option<D::Target>, kind: CopyKind, options: &Options) {
        self.begin_run();
        if let Some((snapshot, content)) = self.copy_selection(target, options) {
            self.use_selection(kind, snapshot, content, &options.separator);
        }
        self.publish();
    }

    /// The snapshot from before and the clipboard the copy produced; `None` when nothing was
    /// copied or the run ended with a message.
    fn copy_selection(
        &mut self,
        target: Option<D::Target>,
        options: &Options,
    ) -> Option<(Snapshot, Content)> {
        let Some(target) = target.filter(|&target| self.desktop.is_valid(target)) else {
            self.notice(messages::NO_TEXT);
            return None;
        };
        // Ctrl+C without a selection interrupts the program in a terminal
        if self.desktop.is_console(target) {
            self.notice(messages::TERMINAL);
            return None;
        }
        if self.desktop.is_above_us(target) {
            self.notice(messages::COPY_ELEVATED);
            return None;
        }
        let mut waited = Duration::ZERO;
        if !self.wait_modifiers(&mut waited) {
            if !self.desktop.stopping() {
                self.notice(messages::COPY_KEYS_HELD);
            }
            return None;
        }
        let snapshot = match self.desktop.snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(%error, "no snapshot before copying");
                self.notice(messages::BUSY);
                return None;
            }
        };
        let sent = self.send_when_released(Chord::Copy, &mut waited, |engine| {
            if engine.desktop.stopping() {
                Err(None)
            } else if !engine.desktop.is_foreground(target) {
                Err(Some(messages::COPY_WINDOW_CHANGED))
            } else {
                Ok(())
            }
        });
        if let Err(unsent) = sent {
            let message = match unsent {
                Unsent::Check(message) => message,
                Unsent::KeysHeld => Some(messages::COPY_KEYS_HELD),
                Unsent::Refused => Some(messages::COPY_WINDOW_CHANGED),
            };
            if let Some(message) = message {
                self.notice(message);
            }
            return None;
        }
        // another window in front already: whether the keys arrived is unknown
        let stayed = self.desktop.is_foreground(target);
        if !self.wait_for_change(snapshot.sequence, options.copy_timeout) {
            if !self.desktop.stopping() {
                self.notice(if stayed {
                    messages::NO_TEXT
                } else {
                    messages::COPY_WINDOW_CHANGED
                });
            }
            return None;
        }
        self.wait_until_written();
        match self.desktop.read() {
            Ok(content) => Some((snapshot, content)),
            Err(error) => {
                tracing::warn!(%error, "copied content not read");
                let sequence = self.desktop.sequence();
                let message = match error {
                    ClipboardError::TooLarge => messages::TOO_LARGE,
                    _ => messages::BUSY,
                };
                let warning = self.put_back(&snapshot, sequence);
                self.tell(message, warning);
                None
            }
        }
    }

    /// A stop only shortens this: a copy that arrives must still be undone.
    fn wait_for_change(&mut self, before: u32, mut limit: Duration) -> bool {
        let mut waited = Duration::ZERO;
        while self.desktop.sequence() == before {
            if self.desktop.stopping() {
                limit = limit.min(STOP_COPY_WAIT);
            }
            if waited >= limit {
                return false;
            }
            self.desktop.sleep(SLICE);
            waited += SLICE;
        }
        true
    }

    fn wait_until_written(&mut self) {
        let mut last = self.desktop.sequence();
        for _ in 0..COPY_SETTLE_ROUNDS {
            self.desktop.sleep(COPY_SETTLE);
            let now = self.desktop.sequence();
            if now == last {
                return;
            }
            last = now;
        }
    }

    /// Ends a copy that did not work out: the snapshot goes back and the user is told why.
    fn undo_copy(&mut self, snapshot: &Snapshot, sequence: u32, message: &str) {
        let warning = self.put_back(snapshot, sequence);
        self.tell(message, warning);
    }

    fn use_selection(
        &mut self,
        kind: CopyKind,
        snapshot: Snapshot,
        content: Content,
        separator: &str,
    ) {
        let copied = content.sequence;
        if self.desktop.stopping() {
            self.put_back(&snapshot, copied);
            return;
        }
        let Some(text) = content.text.as_deref().filter(|text| !text.is_empty()) else {
            return self.undo_copy(&snapshot, copied, messages::NO_TEXT);
        };
        if content.privacy.is_private() {
            if kind == CopyKind::Append {
                self.undo_copy(&snapshot, copied, messages::PRIVATE_NOT_COLLECTED);
            } else {
                self.notice(messages::PRIVATE_UNCHANGED);
            }
            return;
        }
        if text.len() > MAX_TEXT_BYTES {
            return self.undo_copy(&snapshot, copied, messages::TOO_LARGE);
        }
        match kind {
            CopyKind::Append => self.append(&snapshot, &content, text, separator),
            CopyKind::NoLineBreaks => match remove_line_breaks(text) {
                Ok(joined) => {
                    self.write_result(&snapshot, joined, &content.privacy, copied);
                }
                Err(_) => self.undo_copy(&snapshot, copied, messages::TOO_LARGE),
            },
        }
    }

    fn append(&mut self, snapshot: &Snapshot, content: &Content, text: &str, separator: &str) {
        let Ok(appended) = self.collection.prepare(snapshot.sequence, text, separator) else {
            return self.undo_copy(snapshot, content.sequence, messages::TOO_LARGE);
        };
        let joined = appended.text().to_owned();
        let count = appended.count();
        if let Some(written) =
            self.write_result(snapshot, joined, &content.privacy, content.sequence)
        {
            self.collection.commit(appended, written);
            self.collected_at = written;
            self.notice(messages::collected(count));
        }
    }

    /// The new sequence number, or `None` after telling the user.
    fn write_result(
        &mut self,
        snapshot: &Snapshot,
        text: String,
        privacy: &Privacy,
        only_if: u32,
    ) -> Option<u32> {
        let items = vec![Item::Text(text)];
        match self
            .desktop
            .write(items, Retention::Normal, privacy, Some(only_if))
        {
            Ok(written) => Some(written),
            Err(error) => {
                tracing::warn!(%error, "clipboard not written");
                match error {
                    ClipboardError::Modified { sequence } => {
                        self.undo_copy(snapshot, sequence, messages::BUSY);
                    }
                    _ => self.notice(messages::BUSY),
                }
                None
            }
        }
    }
}
