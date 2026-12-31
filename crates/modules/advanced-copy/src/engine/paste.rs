//! Paste: snapshot, convert, close the popup and return focus, wait for the modifiers, write,
//! check the target, Ctrl+V, wait, restore.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tt_core::convert::{Format, available_formats};
use tt_win::clipboard::{ClipboardError, Item, Privacy, Retention, Snapshot};
use tt_win::clipboard_history::{HistoryContent, HistoryError};
use tt_win::input::PASTE_SETTLE;

use super::convert::{Converted, Failure, Source};
use super::desktop::{Chord, Desktop};
use super::{Engine, Event, Options, SLICE, Unsent, messages, temp};
use crate::popup_events::PopupUpdate;

/// Once the module stops or another action waits, the restore comes no later than this after
/// Ctrl+V: the time the target gets to read.
const EARLY_RESTORE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub(crate) enum PasteSource {
    /// The clipboard, converted.
    Current(Format),
    /// An item of the history; `None` pastes it as it was.
    History { id: String, format: Option<Format> },
}

/// Why Ctrl+V was not sent after the clipboard was written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Undelivered {
    Elevated,
    WindowChanged,
    KeysHeld,
    /// The module stops: roll back without a word.
    Stopped,
    /// Esc was pressed in the popup.
    CalledOff,
}

/// What can still call off a paste chosen in the popup.
#[derive(Clone, Default)]
pub(crate) struct PopupGuard {
    /// The popup's window.
    pub(crate) window: Option<isize>,
    /// Set when the user pressed Esc.
    pub(crate) cancelled: Arc<AtomicBool>,
}

/// A converted paste, ready to be written.
struct Parcel {
    items: Vec<Item>,
    /// Flags the write must carry.
    privacy: Privacy,
    from_history: bool,
    /// Present for a choice made in the popup.
    guard: Option<PopupGuard>,
}

impl<D: Desktop> Engine<D> {
    /// A direct hotkey: the target already has the focus.
    pub(crate) fn paste_direct(
        &mut self,
        target: Option<D::Target>,
        format: Format,
        options: &Options,
    ) {
        self.begin_run();
        let (snapshot, content) = match self.hold_clipboard() {
            Ok(held) => held,
            Err(message) => return self.notice(message),
        };
        if content.is_empty() {
            return self.notice(messages::EMPTY);
        }
        let source = Source::of_clipboard(&content);
        if !available_formats(&source.input()).contains(&format) {
            let message = if source.input().is_too_large() {
                messages::TOO_LARGE
            } else {
                messages::NOTHING_TO_PASTE
            };
            return self.notice(message);
        }
        // with restore off the original is replaced by design
        if !snapshot.is_faithful() && options.restore {
            return self.notice(messages::UNFAITHFUL);
        }
        let items = match self.converted(format, source) {
            Ok(items) => items,
            Err(message) => return self.notice(message),
        };
        let parcel = Parcel {
            items,
            privacy: content.privacy.clone(),
            from_history: false,
            guard: None,
        };
        self.deliver(target, snapshot, parcel, options);
    }

    /// A choice made in the popup. The popup stays when the chosen item is gone.
    pub(crate) fn paste_from_popup(
        &mut self,
        choice: PasteSource,
        guard: PopupGuard,
        options: &Options,
    ) {
        self.begin_run();
        let Some(session) = self.session.take() else {
            return;
        };
        // the list, the preview and the warnings were about something else
        if session.snapshot.sequence != self.desktop.sequence() {
            return self.fail_in_popup(messages::CLIPBOARD_CHANGED);
        }
        let content = &session.content;
        let parcel = match &choice {
            PasteSource::Current(format) => self
                .converted(*format, Source::of_clipboard(content))
                .map(|items| (items, content.privacy.clone(), false)),
            PasteSource::History { id, format } => match self.desktop.history_item(id) {
                Ok(item) => self
                    .history_items(item, *format)
                    .map(|items| (items, Privacy::default(), true)),
                Err(HistoryError::Removed) => {
                    self.session = Some(session);
                    (self.emit)(Event::Popup(PopupUpdate::ItemRemoved(id.clone())));
                    return;
                }
                Err(error) => {
                    tracing::warn!(%error, "history item not read");
                    Err(messages::HISTORY_UNREADABLE)
                }
            },
        };
        // Esc, or the user moved to another window: close and say nothing
        if self.abandoned(session.target, &guard) {
            tracing::info!("popup paste called off");
            (self.emit)(Event::ClosePopup);
            return;
        }
        let (items, privacy, from_history) = match parcel {
            Ok(parcel) => parcel,
            Err(message) => return self.fail_in_popup(message),
        };
        // activate first: only the foreground process may hand the focus over
        if let Some(target) = session.target {
            self.desktop.activate(target);
        }
        (self.emit)(Event::ClosePopup);
        if let Some(target) = session.target
            && !self.abandoned(session.target, &guard)
        {
            self.desktop.activate(target);
        }
        let parcel = Parcel {
            items,
            privacy,
            from_history,
            guard: Some(guard),
        };
        self.deliver(session.target, session.snapshot, parcel, options);
    }

    fn fail_in_popup(&mut self, message: &str) {
        (self.emit)(Event::ClosePopup);
        self.notice(message);
    }

    /// Esc was pressed, or something other than the popup and the target is in front.
    fn abandoned(&mut self, target: Option<D::Target>, guard: &PopupGuard) -> bool {
        if guard.cancelled.load(Ordering::SeqCst) {
            return true;
        }
        let on_target = target.is_some_and(|target| self.desktop.is_foreground(target));
        let on_popup = guard
            .window
            .is_some_and(|window| self.desktop.popup_in_front(window));
        !on_target && !on_popup
    }

    /// Like [`Self::abandoned`], right before the write. A closed or elevated target is left to
    /// the failure rule, which has its own messages.
    fn abandoned_before_write(&mut self, target: Option<D::Target>, guard: &PopupGuard) -> bool {
        if guard.cancelled.load(Ordering::SeqCst) {
            return true;
        }
        let reachable =
            target.filter(|&t| self.desktop.is_valid(t) && !self.desktop.is_above_us(t));
        reachable.is_some() && self.abandoned(target, guard)
    }

    /// Converts, writing the file of a file format.
    fn converted(&mut self, format: Format, source: Source) -> Result<Vec<Item>, &'static str> {
        let converted =
            self.converter
                .convert(format, source)
                .map_err(|failure| match failure {
                    Failure::NotAvailable => messages::NOTHING_TO_PASTE,
                    Failure::TooLarge => messages::TOO_LARGE,
                    Failure::Failed => messages::CONVERT_FAILED,
                })?;
        Ok(match converted {
            Converted::Text(text) => vec![Item::Text(text)],
            Converted::File(kind, contents) => {
                self.cleanup_temp();
                let time = tt_win::clock::local_time(self.desktop.now())
                    .ok_or(messages::CONVERT_FAILED)?;
                let path = temp::write(&self.temp_dir, kind, time, &contents).map_err(|error| {
                    tracing::warn!(%error, "temporary file not written");
                    messages::CONVERT_FAILED
                })?;
                vec![Item::Files(vec![path])]
            }
        })
    }

    fn history_items(
        &mut self,
        item: HistoryContent,
        format: Option<Format>,
    ) -> Result<Vec<Item>, &'static str> {
        if let Some(format) = format {
            return self.converted(format, Source::of_history(&item));
        }
        let mut items = Vec::new();
        if let Some(text) = item.text {
            items.push(Item::Text(text));
        }
        if let Some(html) = item.html {
            items.push(Item::Html(html.into_bytes()));
        }
        if let Some(rtf) = item.rtf {
            items.push(Item::Rtf(rtf.into_bytes()));
        }
        if let Some(png) = item.bitmap {
            match tt_win::imaging::to_dib(&png) {
                Ok(dib) => items.push(Item::Dib(dib)),
                Err(error) => tracing::warn!(%error, "no bitmap for this item"),
            }
            items.push(Item::Png(png));
        }
        if items.is_empty() {
            return Err(messages::NOTHING_TO_PASTE);
        }
        Ok(items)
    }

    fn deliver(
        &mut self,
        target: Option<D::Target>,
        snapshot: Snapshot,
        parcel: Parcel,
        options: &Options,
    ) {
        let mut waited = Duration::ZERO;
        let keys_free = self.wait_modifiers(&mut waited);
        let called_off = parcel
            .guard
            .as_ref()
            .is_some_and(|guard| self.abandoned_before_write(target, guard));
        if self.desktop.stopping() || called_off {
            tracing::info!(called_off, "nothing written");
            return;
        }
        let from_popup = parcel.guard.is_some();
        let restore = options.restore && snapshot.is_faithful();
        // a history paste carries the markers: it must not add a history entry
        let retention = if restore || parcel.from_history {
            Retention::Temporary
        } else {
            Retention::Normal
        };
        let written = match self.desktop.write(
            parcel.items,
            retention,
            &parcel.privacy,
            Some(snapshot.sequence),
        ) {
            Ok(written) => written,
            Err(ClipboardError::Changed) if from_popup => {
                return self.notice(messages::CLIPBOARD_CHANGED);
            }
            Err(error) => return self.write_failed(snapshot, error),
        };
        // our own result on top of an earlier leftover is not "someone else copied"
        if !restore
            && let Some(offer) = self.offer.as_mut()
            && offer.sequence == snapshot.sequence
        {
            offer.sequence = written;
        }
        let undelivered = if keys_free {
            self.send_paste(target, parcel.guard.as_ref(), waited).err()
        } else {
            Some(Undelivered::KeysHeld)
        };
        tracing::info!(sent = undelivered.is_none(), "paste");
        match undelivered {
            Some(why) => self.undelivered(snapshot, written, why),
            None if restore => self.restore_later(snapshot, written, options.restore_delay),
            None => {}
        }
    }

    fn write_failed(&mut self, snapshot: Snapshot, error: ClipboardError) {
        tracing::warn!(%error, "clipboard not written");
        let mut warning = None;
        let message = match error {
            // emptied by the failed write: put the original back at once
            ClipboardError::Modified { sequence } => {
                warning = self.put_back(&snapshot, sequence);
                messages::BUSY
            }
            // the write may still have happened, or yet do so
            ClipboardError::Timeout => {
                let current = self.desktop.sequence();
                if current != snapshot.sequence && snapshot.privacy.is_private() {
                    warning = self.put_back(&snapshot, current);
                } else if current != snapshot.sequence && snapshot.is_faithful() {
                    self.offer_restore(snapshot, current);
                }
                messages::BUSY
            }
            ClipboardError::Busy | ClipboardError::Changed => messages::BUSY,
            ClipboardError::Os(_) | ClipboardError::TooLarge => messages::CONVERT_FAILED,
        };
        self.publish();
        self.tell(message, warning);
    }

    fn check_target(&mut self, target: Option<D::Target>) -> Result<(), Undelivered> {
        let target = target.ok_or(Undelivered::WindowChanged)?;
        if !self.desktop.is_valid(target) {
            Err(Undelivered::WindowChanged)
        } else if self.desktop.is_above_us(target) {
            Err(Undelivered::Elevated)
        } else if !self.desktop.is_foreground(target) {
            Err(Undelivered::WindowChanged)
        } else {
            Ok(())
        }
    }

    fn send_paste(
        &mut self,
        target: Option<D::Target>,
        guard: Option<&PopupGuard>,
        mut waited: Duration,
    ) -> Result<(), Undelivered> {
        self.check_target(target)?;
        // clipboard listeners still hold the clipboard right after a write
        self.desktop.sleep(PASTE_SETTLE);
        let sent = self.send_when_released(Chord::Paste, &mut waited, |engine| {
            if engine.desktop.stopping() {
                return Err(Undelivered::Stopped);
            }
            if guard.is_some_and(|guard| guard.cancelled.load(Ordering::SeqCst)) {
                return Err(Undelivered::CalledOff);
            }
            engine.check_target(target)
        });
        sent.map_err(|unsent| match unsent {
            Unsent::Check(why) => why,
            Unsent::KeysHeld => Undelivered::KeysHeld,
            Unsent::Refused => Undelivered::WindowChanged,
        })
    }

    /// The failure rule. The result stays on the clipboard and the original is offered, except
    /// for private content, which is put back at once.
    fn undelivered(&mut self, snapshot: Snapshot, written: u32, why: Undelivered) {
        let private = snapshot.privacy.is_private();
        let message = match why {
            Undelivered::Stopped | Undelivered::CalledOff => None,
            _ if private => Some(messages::PRIVATE_FAILED),
            Undelivered::Elevated => Some(messages::PASTE_ELEVATED),
            Undelivered::WindowChanged => Some(messages::WINDOW_CHANGED),
            Undelivered::KeysHeld => Some(messages::PASTE_KEYS_HELD),
        };
        let mut warning = None;
        if private || message.is_none() {
            warning = self.put_back(&snapshot, written);
        } else if snapshot.is_faithful() {
            self.offer_restore(snapshot, written);
        }
        self.publish();
        if let Some(message) = message {
            self.tell(message, warning);
        }
    }

    fn restore_later(&mut self, snapshot: Snapshot, written: u32, delay: Duration) {
        let mut waited = Duration::ZERO;
        let mut limit = delay;
        while waited < limit {
            // the target keeps its time to read, a waiting action or a stop gets no more
            if self.desktop.stopping() || self.hurry.load(Ordering::SeqCst) {
                limit = delay.min(EARLY_RESTORE);
                if waited >= limit {
                    break;
                }
            }
            let slice = (limit - waited).min(SLICE);
            self.desktop.sleep(slice);
            waited += slice;
        }
        if let Some(warning) = self.put_back(&snapshot, written) {
            self.notice(warning);
        }
        self.publish();
    }
}
