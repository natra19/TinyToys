//! Moves shortcuts that are still the old defaults to the new ones, once.
//!
//! Every default is written to the file, so a stored value equal to an old default was never
//! chosen. A value the user chose, and a cleared shortcut, are left alone.

use toml::{Table, Value};

use super::Settings;
use super::tables::built_in;
use crate::Hotkey;

/// Written to every saved file: which defaults its shortcuts are based on.
pub(super) const MARKER: &str = "hotkey_defaults";
pub(super) const CURRENT: i64 = 2;

type Field = fn(&mut Settings) -> &mut Option<Hotkey>;

/// Each shortcut whose default changed, with the default it had.
const MOVED: [(Field, &str); 11] = [
    (|s| &mut s.quick_access.open_hotkey, "Win+Alt+Q"),
    (|s| &mut s.advanced_copy.popup_hotkey, "Win+Alt+V"),
    (|s| &mut s.advanced_copy.plain_text_hotkey, "Ctrl+Win+Alt+V"),
    (
        |s| &mut s.advanced_copy.append_copy_hotkey,
        "Ctrl+Win+Alt+C",
    ),
    (
        |s| &mut s.advanced_copy.copy_no_line_breaks_hotkey,
        "Ctrl+Win+Alt+X",
    ),
    (|s| &mut s.always_on_top.toggle_hotkey, "Win+Ctrl+T"),
    (|s| &mut s.desk_notes.new_note_hotkey, "Ctrl+Win+Alt+N"),
    (
        |s| &mut s.desk_notes.clipboard_note_hotkey,
        "Ctrl+Win+Alt+B",
    ),
    (|s| &mut s.desk_notes.toggle_all_hotkey, "Ctrl+Win+Alt+H"),
    (|s| &mut s.performance.open_hotkey, "Win+Alt+P"),
    (|s| &mut s.performance.overlay.toggle_hotkey, "Win+Alt+O"),
];

/// Every shortcut written in `document`, at any depth.
fn taken(document: &Table, found: &mut Vec<Hotkey>) {
    for (key, value) in document {
        match value {
            Value::Table(table) => taken(table, found),
            Value::String(text) if key.ends_with("hotkey") => {
                found.extend(text.parse::<Hotkey>().ok())
            }
            _ => {}
        }
    }
}

/// `document` is the file as loaded; `settings` what was read from it.
pub(super) fn run(settings: &mut Settings, document: &Table) {
    if document.contains_key(MARKER) {
        return;
    }
    let mut chosen = Vec::new();
    taken(document, &mut chosen);
    let mut defaults = Settings::default();
    for (field, old) in MOVED {
        let new = *field(&mut defaults);
        let current = field(settings);
        // a new default that another action holds would leave one of the two without it
        if *current == Some(built_in(old)) && !new.is_some_and(|new| chosen.contains(&new)) {
            *current = new;
        }
    }
}

/// Earlier versions defaulted `use_windows_keys` to true and wrote no `windows_keys_asked`.
/// Existing files keep what they had without asking; fresh or empty files stay unanswered.
pub(super) fn windows_keys(settings: &mut Settings, document: &Table) {
    if document.is_empty() {
        return;
    }
    let table = document.get("screen_capture").and_then(Value::as_table);
    if table.is_some_and(|table| table.contains_key("windows_keys_asked")) {
        return;
    }
    settings.screen_capture.windows_keys_asked = true;
    let has_valid_choice = table
        .and_then(|table| table.get("use_windows_keys"))
        .and_then(Value::as_bool)
        .is_some();
    if !has_valid_choice {
        settings.screen_capture.use_windows_keys = true;
    }
}

#[cfg(test)]
mod tests;
