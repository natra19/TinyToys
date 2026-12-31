//! Results of actions as the user reads them.

pub const PROCESS_GONE: &str = "That process already ended.";
pub const LIST_UNREADABLE: &str = "Couldn't read the process list.";
pub const CLIPBOARD_BUSY: &str = "Clipboard is busy. Try again.";

/// The message after ending; `None` when every process ended. `not_ended` counts failures and
/// skipped members; `name` is that of the chosen process.
pub fn end_result(name: &str, ended: usize, not_ended: usize) -> Option<String> {
    match (ended, not_ended) {
        (_, 0) => None,
        (0, 1) => Some(format!("Couldn't end {name}.")),
        _ => {
            let noun = if ended == 1 { "process" } else { "processes" };
            Some(format!(
                "Ended {ended} {noun}. {not_ended} couldn't be ended."
            ))
        }
    }
}

/// A priority or efficiency mode change failed.
pub fn change_failed(name: &str) -> String {
    format!("Couldn't change {name}.")
}
