//! What the engine sends to an open popup.

use tt_core::convert::Format;

use crate::popup::{Current, HistoryState, PreviewTarget};

pub(crate) enum PopupUpdate {
    Open(Box<Current>),
    Preview(PreviewTarget, Result<String, String>),
    History(HistoryState),
    ItemFormats(String, Vec<Format>),
    ItemRemoved(String),
    /// The formats or preview of this item could not be read: the state the history view takes,
    /// `None` when the item is gone.
    ItemFailed(String, Option<HistoryState>),
    Collected(usize),
}
