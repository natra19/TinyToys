//! The state machine of paste and copy runs. It runs on the module's worker thread, one call at
//! a time, and reaches Windows only through [`Desktop`]. It reports through [`Event`]s.
//! Clipboard content is never logged.

use std::path::PathBuf;
use std::time::Duration;

use tt_core::append::Collection;
use tt_core::settings::AdvancedCopy;
use tt_win::clipboard::{ClipboardError, Content, Privacy, Restored, Retention, Snapshot};
use tt_win::input::InputError;

pub(crate) mod convert;
mod copy;
pub(crate) mod desktop;
pub(crate) mod messages;
mod paste;
mod session;
mod temp;
pub(crate) mod windows;
pub(crate) mod worker;

#[cfg(test)]
mod tests;

pub(crate) use copy::CopyKind;
pub(crate) use paste::{PasteSource, PopupGuard};
pub(crate) use session::Session;

use convert::Converter;
use desktop::{Chord, Desktop};

/// How long a paste or copy waits for the hotkey's modifiers to be released.
const MODIFIER_WAIT: Duration = Duration::from_millis(1000);
/// Waits are cut into slices of this length, so that a stop is noticed.
const SLICE: Duration = Duration::from_millis(10);
/// How long a restore that finds the clipboard busy is tried again, how often, and how long
/// once the module stops.
const RESTORE_WINDOW: Duration = Duration::from_secs(5);
const RESTORE_PAUSE: Duration = Duration::from_millis(200);
const STOP_RESTORE_WINDOW: Duration = Duration::from_millis(1000);

/// The settings of one run.
#[derive(Clone, Debug)]
pub(crate) struct Options {
    pub(crate) restore: bool,
    pub(crate) restore_delay: Duration,
    pub(crate) copy_timeout: Duration,
    pub(crate) separator: String,
}

impl Options {
    pub(crate) fn from_settings(settings: &AdvancedCopy) -> Self {
        Self {
            restore: settings.restore_clipboard,
            restore_delay: Duration::from_millis(settings.restore_delay_ms.into()),
            copy_timeout: Duration::from_millis(settings.copy_timeout_ms.into()),
            separator: settings.append_separator.clone(),
        }
    }
}

/// What the tray and the settings page show. Each part holds while the clipboard still has the
/// sequence number next to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) collected: Option<(usize, u32)>,
    pub(crate) restore: Option<u32>,
}

/// What the engine asks the UI thread to do.
pub(crate) enum Event {
    Notice(String),
    Status(Status),
    ClosePopup,
    Popup(crate::popup_events::PopupUpdate),
}

/// The original clipboard, kept for "Restore previous clipboard" until it is put back, someone
/// else changes the clipboard, or the module stops.
struct Offer {
    snapshot: Snapshot,
    sequence: u32,
}

/// Why a chord did not reach its window.
enum Unsent<E> {
    Check(E),
    KeysHeld,
    /// Nothing or only part of it was sent: the window in front does not take input from us.
    Refused,
}

pub(crate) struct Engine<D: Desktop> {
    pub(crate) desktop: D,
    emit: Box<dyn FnMut(Event) + Send>,
    converter: Converter,
    temp_dir: PathBuf,
    collection: Collection,
    /// Sequence number at which the collection is live.
    collected_at: u32,
    offer: Option<Offer>,
    session: Option<Session<D::Target>>,
    /// Set by the worker while another action waits for this run.
    pub(crate) hurry: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl<D: Desktop> Engine<D> {
    pub(crate) fn new(
        desktop: D,
        temp_dir: PathBuf,
        converter: Converter,
        emit: impl FnMut(Event) + Send + 'static,
    ) -> Self {
        Self {
            hurry: std::sync::Arc::default(),
            desktop,
            emit: Box::new(emit),
            converter,
            temp_dir,
            collection: Collection::new(),
            collected_at: 0,
            offer: None,
            session: None,
        }
    }

    pub(crate) fn cleanup_temp(&mut self) {
        let now = self.desktop.now();
        temp::cleanup(&self.temp_dir, now);
    }

    pub(crate) fn clear_collection(&mut self) {
        self.collection.clear();
        self.publish();
        (self.emit)(Event::Popup(crate::popup_events::PopupUpdate::Collected(0)));
    }

    /// Whether the paste popup has a session.
    pub(crate) fn popup_open(&self) -> bool {
        self.session.is_some()
    }

    /// The tray entry. Does nothing once something else was copied.
    pub(crate) fn restore_previous(&mut self) {
        let Some(offer) = self.offer.take() else {
            return;
        };
        if let Some(warning) = self.put_back(&offer.snapshot, offer.sequence) {
            self.notice(warning);
        }
        self.publish();
    }

    fn notice(&mut self, text: impl Into<String>) {
        (self.emit)(Event::Notice(text.into()));
    }

    /// One notice for what happened and what became of the clipboard from before.
    fn tell(&mut self, message: &str, warning: Option<&str>) {
        match warning {
            Some(warning) => self.notice(format!("{message} {warning}")),
            None => self.notice(message),
        }
    }

    fn publish(&mut self) {
        let count = self.collection.count(self.collected_at);
        let status = Status {
            collected: (count > 0).then_some((count, self.collected_at)),
            restore: self.offer.as_ref().map(|offer| offer.sequence),
        };
        (self.emit)(Event::Status(status));
    }

    /// Forgets the offer to restore once something else is on the clipboard.
    fn begin_run(&mut self) {
        let current = self.desktop.sequence();
        if self.offer.as_ref().is_some_and(|o| o.sequence != current) {
            self.offer = None;
            self.publish();
        }
    }

    /// What was live on the clipboard stays so across a restore of it.
    fn restored(&mut self, before: u32, after: u32) {
        let was_live = self.collection.count(before) > 0;
        self.collection.restored(before, after);
        if was_live {
            self.collected_at = after;
        }
        if let Some(offer) = self.offer.as_mut().filter(|o| o.sequence == before) {
            offer.sequence = after;
        }
    }

    /// Keeps `snapshot` for the tray. A snapshot of what an earlier offer left behind does not
    /// replace that offer: its original is the one the user wants back.
    fn offer_restore(&mut self, snapshot: Snapshot, sequence: u32) {
        match self.offer.as_mut() {
            Some(offer) if offer.sequence == snapshot.sequence => offer.sequence = sequence,
            _ => self.offer = Some(Offer { snapshot, sequence }),
        }
    }

    /// Puts `snapshot` back unless someone wrote after `only_if`, and keeps it for the tray if
    /// that fails. Returns what the user has to be told.
    fn put_back(&mut self, snapshot: &Snapshot, only_if: u32) -> Option<&'static str> {
        let private = snapshot.privacy.is_private();
        // writing a snapshot that holds nothing would only empty the clipboard
        if !snapshot.is_faithful() && snapshot.formats.is_empty() {
            if private {
                self.clear_own(only_if);
            }
            return Some(messages::RESTORE_LOST);
        }
        match self.restore(snapshot, only_if) {
            Ok(Restored::Done(after)) => {
                self.restored(snapshot.sequence, after);
                (!snapshot.is_faithful()).then_some(messages::RESTORE_PARTIAL)
            }
            // something newer is there, and it stays
            Ok(Restored::Changed) => None,
            Err(mut sequence) => {
                // private content must not stay behind
                if private {
                    sequence = self.clear_own(sequence);
                }
                self.offer_restore(snapshot.clone(), sequence);
                Some(messages::RESTORE_PENDING)
            }
        }
    }

    /// Empties the clipboard if it still holds what was there at `only_if`; the sequence
    /// number afterwards.
    fn clear_own(&mut self, only_if: u32) -> u32 {
        let privacy = Privacy::default();
        let cleared = self
            .desktop
            .write(Vec::new(), Retention::Temporary, &privacy, Some(only_if));
        match cleared {
            Ok(sequence) | Err(ClipboardError::Modified { sequence }) => sequence,
            Err(error) => {
                tracing::warn!(%error, "own result not cleared");
                only_if
            }
        }
    }

    /// Tries for a while. `Err` carries the sequence number at which trying again is safe.
    fn restore(&mut self, snapshot: &Snapshot, mut only_if: u32) -> Result<Restored, u32> {
        let mut waited = Duration::ZERO;
        loop {
            let error = match self.desktop.restore(snapshot, Some(only_if)) {
                Ok(done) => return Ok(done),
                Err(error) => error,
            };
            // emptied and not filled: the clipboard is still ours to fill
            if let ClipboardError::Modified { sequence } = error {
                only_if = sequence;
            }
            let limit = if self.desktop.stopping() {
                STOP_RESTORE_WINDOW
            } else {
                RESTORE_WINDOW
            };
            if waited >= limit {
                tracing::warn!(%error, "restore failed");
                return Err(only_if);
            }
            self.desktop.sleep(RESTORE_PAUSE);
            waited += RESTORE_PAUSE;
        }
    }

    /// The snapshot and what it holds, taken at one sequence number.
    fn hold_clipboard(&mut self) -> Result<(Snapshot, Content), &'static str> {
        let failed = |error: ClipboardError| {
            tracing::warn!(%error, "clipboard not read");
            match error {
                ClipboardError::TooLarge => messages::TOO_LARGE,
                _ => messages::BUSY,
            }
        };
        let mut snapshot = self.desktop.snapshot().map_err(failed)?;
        let mut content = self.desktop.read().map_err(failed)?;
        if content.sequence != snapshot.sequence {
            snapshot = self.desktop.snapshot().map_err(failed)?;
            content = self.desktop.read().map_err(failed)?;
        }
        if content.sequence != snapshot.sequence {
            return Err(messages::BUSY);
        }
        Ok((snapshot, content))
    }

    /// False when a modifier stayed down, or the module stops.
    /// Waits for the modifiers to be released. All waits of one run share `waited`.
    fn wait_modifiers(&mut self, waited: &mut Duration) -> bool {
        while self.desktop.modifiers_held() {
            if *waited >= MODIFIER_WAIT || self.desktop.stopping() {
                return false;
            }
            self.desktop.sleep(SLICE);
            *waited += SLICE;
        }
        true
    }

    /// Sends `chord` once no modifier is down and `check` passes, right before it. A key
    /// pressed just before the send is waited for again, within the same limit.
    fn send_when_released<E>(
        &mut self,
        chord: Chord,
        waited: &mut Duration,
        mut check: impl FnMut(&mut Self) -> Result<(), E>,
    ) -> Result<(), Unsent<E>> {
        loop {
            let released = self.wait_modifiers(waited);
            check(self).map_err(Unsent::Check)?;
            if !released {
                return Err(Unsent::KeysHeld);
            }
            match self.desktop.send(chord) {
                Ok(()) => return Ok(()),
                Err(InputError::ModifiersHeld) if *waited < MODIFIER_WAIT => {
                    self.desktop.sleep(SLICE);
                    *waited += SLICE;
                }
                Err(error) => {
                    tracing::warn!(%error, ?chord, "keys not sent");
                    return Err(match error {
                        InputError::ModifiersHeld => Unsent::KeysHeld,
                        InputError::Partial { .. } => Unsent::Refused,
                    });
                }
            }
        }
    }
}
