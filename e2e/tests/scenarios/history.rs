//! The only code that touches the clipboard history. It looks for the tests' own markers and
//! never prints, stores or asserts on anything else.

use std::collections::HashSet;
use std::time::Duration;

use e2e::{Desk, wait_for};
use tt_win::clipboard_history::{count, delete, ids, is_enabled, list, read_item};

const HISTORY_VARIABLE: &str = "TINYTOYS_E2E_HISTORY";
/// In every text of a test that may reach the history.
pub const MARKER: &str = "TT-AP";
const TIMEOUT: Duration = Duration::from_secs(5);

/// Scenarios that add history entries push out the user's oldest ones: they run only when
/// asked for.
pub fn history_allowed(desk: &Desk) -> bool {
    if std::env::var_os(HISTORY_VARIABLE).is_none() {
        desk.skip("adds to the clipboard history; set TINYTOYS_E2E_HISTORY=1 to run it once");
        return false;
    }
    true
}

pub fn history_enabled() -> bool {
    is_enabled(TIMEOUT).unwrap_or(false)
}

/// Ids of the history entries that are the tests' own.
pub fn marker_ids() -> Vec<String> {
    let entries = list(TIMEOUT).unwrap_or_default();
    entries
        .into_iter()
        .filter(|entry| {
            let preview = entry.preview.as_deref();
            preview.is_some_and(|text| text.contains(MARKER))
        })
        .map(|entry| entry.id)
        .collect()
}

/// The history holds this many items; a new one then pushes out the oldest.
const CAPACITY: usize = 25;

/// True if `adding` entries fit without pushing out one of the user's. Reads only the number
/// of items.
pub fn history_has_room(desk: &Desk, adding: usize) -> bool {
    match count(TIMEOUT) {
        Ok(held) if held + adding <= CAPACITY => true,
        Ok(held) => {
            desk.skip(&format!(
                "the clipboard history holds {held} of {CAPACITY} items, no room for {adding}"
            ));
            false
        }
        Err(error) => {
            desk.skip(&format!("the clipboard history cannot be counted: {error}"));
            false
        }
    }
}

/// The entries a scenario made: new since [`OwnEntries::start`] and carrying a test marker.
/// The text of older items is never read. Dropping it deletes what is left.
pub struct OwnEntries {
    before: HashSet<String>,
}

impl OwnEntries {
    pub fn start() -> Self {
        let before = ids(TIMEOUT).expect("history ids").into_iter().collect();
        Self { before }
    }

    fn new_ones(&self) -> Vec<String> {
        let mut new = ids(TIMEOUT).unwrap_or_default();
        new.retain(|id| !self.before.contains(id));
        new.retain(|id| {
            let content = read_item(id, TIMEOUT).ok();
            content
                .and_then(|c| c.text)
                .is_some_and(|text| text.starts_with(MARKER))
        });
        new
    }

    /// Waits for the entry of the last step and deletes it.
    #[track_caller]
    pub fn forget_next(&self) {
        let new = wait_for("the history entry of the copy", || {
            Some(self.new_ones()).filter(|new| !new.is_empty())
        });
        for id in new {
            delete(&id, TIMEOUT).expect("history delete");
        }
    }
}

impl Drop for OwnEntries {
    fn drop(&mut self) {
        for id in self.new_ones() {
            let _ = delete(&id, TIMEOUT);
        }
    }
}

/// Deletes the tests' entries also when the scenario fails.
pub struct ForgetOnDrop;

impl Drop for ForgetOnDrop {
    fn drop(&mut self) {
        for id in marker_ids() {
            let _ = delete(&id, TIMEOUT);
        }
    }
}
