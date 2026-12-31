//! Everything a run needs from Windows, so that the state machine can be tested with a fake.

use std::time::{Duration, SystemTime};

use tt_win::clipboard::{ClipboardError, Content, Item, Privacy, Restored, Retention, Snapshot};
use tt_win::clipboard_history::{HistoryContent, HistoryEntry, HistoryError};
use tt_win::input::InputError;

/// The two key chords the app ever sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chord {
    Copy,
    Paste,
}

pub(crate) trait Desktop {
    /// A window captured when the hotkey was pressed.
    type Target: Copy + Send + 'static;

    fn sequence(&mut self) -> u32;
    fn snapshot(&mut self) -> Result<Snapshot, ClipboardError>;
    fn read(&mut self) -> Result<Content, ClipboardError>;
    fn write(
        &mut self,
        items: Vec<Item>,
        retention: Retention,
        privacy: &Privacy,
        only_if: Option<u32>,
    ) -> Result<u32, ClipboardError>;
    fn restore(
        &mut self,
        snapshot: &Snapshot,
        only_if: Option<u32>,
    ) -> Result<Restored, ClipboardError>;

    fn modifiers_held(&mut self) -> bool;
    fn send(&mut self, chord: Chord) -> Result<(), InputError>;

    fn activate(&mut self, target: Self::Target) -> bool;
    fn is_valid(&mut self, target: Self::Target) -> bool;
    fn is_foreground(&mut self, target: Self::Target) -> bool;
    fn is_above_us(&mut self, target: Self::Target) -> bool;
    fn is_console(&mut self, target: Self::Target) -> bool;
    /// Whether the paste menu's window is in front.
    fn popup_in_front(&mut self, window: isize) -> bool;

    fn sleep(&mut self, time: Duration);
    /// The module is stopping: finish or roll back.
    fn stopping(&self) -> bool;
    fn now(&mut self) -> SystemTime;

    fn history(&mut self) -> Result<Vec<HistoryEntry>, HistoryError>;
    fn history_item(&mut self, id: &str) -> Result<HistoryContent, HistoryError>;
}
