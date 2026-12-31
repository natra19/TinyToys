//! The texts of the spec's "Error cases" table, word for word.

pub(crate) const EMPTY: &str = "Clipboard is empty.";
pub(crate) const NOTHING_TO_PASTE: &str = "Nothing to paste in this format.";
pub(crate) const BUSY: &str = "Clipboard is busy. Try again.";
pub(crate) const TOO_LARGE: &str = "Text is too large.";
pub(crate) const CONVERT_FAILED: &str = "Couldn't convert the clipboard.";
pub(crate) const UNFAITHFUL: &str = "Can't keep your clipboard. Use the popup to paste anyway.";
pub(crate) const PASTE_ELEVATED: &str = "Can't paste into an administrator window. Press Ctrl+V.";
pub(crate) const COPY_ELEVATED: &str = "Can't copy from an administrator window.";
pub(crate) const WINDOW_CHANGED: &str = "Window changed. Press Ctrl+V to paste.";
pub(crate) const PASTE_KEYS_HELD: &str = "Keys still held. Press Ctrl+V to paste.";
pub(crate) const COPY_KEYS_HELD: &str = "Keys still held. Nothing copied.";
pub(crate) const PRIVATE_FAILED: &str = "Couldn't paste private content.";
pub(crate) const NO_TEXT: &str = "No text selected.";
pub(crate) const HISTORY_UNREADABLE: &str = "Can't read clipboard history.";
// not in the spec's table: the popup could not take the keyboard
pub(crate) const NO_POPUP: &str = "Couldn't open the paste menu.";
pub(crate) const PRIVATE_NOT_COLLECTED: &str = "Private content isn't collected.";
pub(crate) const PRIVATE_UNCHANGED: &str = "Private content copied unchanged.";
pub(crate) const CLIPBOARD_CHANGED: &str = "Clipboard changed. Open the menu again.";
pub(crate) const COPY_WINDOW_CHANGED: &str = "Window changed. Nothing copied.";
// warnings about the clipboard from before, added to the message of the run
pub(crate) const RESTORE_PENDING: &str =
    "Couldn't restore your clipboard. Use Restore previous clipboard in the tray.";
pub(crate) const RESTORE_PARTIAL: &str = "Your previous clipboard was only partly restored.";
pub(crate) const RESTORE_LOST: &str = "Your previous clipboard couldn't be restored.";
pub(crate) const TERMINAL: &str = "Copy commands don't work in terminals.";

pub(crate) fn collected(count: usize) -> String {
    let items = if count == 1 { "item" } else { "items" };
    format!("Collected {count} {items}")
}
