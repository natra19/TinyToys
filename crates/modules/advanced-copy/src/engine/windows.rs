//! The real side of [`Desktop`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use tt_win::clipboard::{
    self, ClipboardError, Content, Item, Privacy, READ_TIMEOUT, Restored, Retention, Snapshot,
};
use tt_win::clipboard_history::{self, HistoryContent, HistoryEntry, HistoryError};
use tt_win::focus::Target;
use tt_win::input::{self, InputError, Modifiers};

use super::desktop::{Chord, Desktop};

const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;

pub(crate) struct RealDesktop {
    pub(crate) stop: Arc<AtomicBool>,
}

impl Desktop for RealDesktop {
    type Target = Target;

    fn sequence(&mut self) -> u32 {
        clipboard::sequence_number()
    }

    fn snapshot(&mut self) -> Result<Snapshot, ClipboardError> {
        clipboard::snapshot(READ_TIMEOUT)
    }

    fn read(&mut self) -> Result<Content, ClipboardError> {
        clipboard::read(READ_TIMEOUT)
    }

    fn write(
        &mut self,
        items: Vec<Item>,
        retention: Retention,
        privacy: &Privacy,
        only_if: Option<u32>,
    ) -> Result<u32, ClipboardError> {
        // desktop tests must not push the user's items out of the clipboard history
        #[cfg(test)]
        let retention = {
            let _ = retention;
            Retention::Temporary
        };
        clipboard::write(items, retention, privacy, only_if, READ_TIMEOUT)
    }

    fn restore(
        &mut self,
        snapshot: &Snapshot,
        only_if: Option<u32>,
    ) -> Result<Restored, ClipboardError> {
        clipboard::restore(snapshot, only_if, READ_TIMEOUT)
    }

    fn modifiers_held(&mut self) -> bool {
        input::held_modifiers().any()
    }

    fn send(&mut self, chord: Chord) -> Result<(), InputError> {
        let key = match chord {
            Chord::Copy => VK_C,
            Chord::Paste => VK_V,
        };
        input::send_chord(Modifiers::CTRL, key)
    }

    fn activate(&mut self, target: Target) -> bool {
        target.activate()
    }

    fn is_valid(&mut self, target: Target) -> bool {
        target.is_valid()
    }

    fn is_foreground(&mut self, target: Target) -> bool {
        target.is_foreground()
    }

    fn is_above_us(&mut self, target: Target) -> bool {
        target.is_above_us()
    }

    fn is_console(&mut self, target: Target) -> bool {
        target.is_console()
    }

    fn popup_in_front(&mut self, window: isize) -> bool {
        Target::from_window(window).is_some_and(|popup| popup.is_foreground())
    }

    fn sleep(&mut self, time: Duration) {
        thread::sleep(time);
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn now(&mut self) -> SystemTime {
        SystemTime::now()
    }

    fn history(&mut self) -> Result<Vec<HistoryEntry>, HistoryError> {
        clipboard_history::list(READ_TIMEOUT)
    }

    fn history_item(&mut self, id: &str) -> Result<HistoryContent, HistoryError> {
        clipboard_history::read_item(id, READ_TIMEOUT)
    }
}
