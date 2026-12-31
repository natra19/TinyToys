//! Clipboard writes by tests. They stay out of the clipboard history unless a
//! history test asks otherwise, a few times per run.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use crate::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};

/// History entries one test process may create: each pushes out one of the user's.
const HISTORY_LIMIT: usize = 3;

static HISTORY_WRITES: AtomicUsize = AtomicUsize::new(0);

fn write(items: Vec<Item>, retention: Retention) -> Result<u32, String> {
    clipboard::write(items, retention, &Privacy::default(), None, READ_TIMEOUT)
        .map_err(|e| e.to_string())
}

/// Writes with the exclusion format; the content still counts as not private.
pub fn write_clipboard(items: Vec<Item>) -> Result<u32, String> {
    write(items, Retention::Temporary)
}

/// Writes a normal entry that lands in the user's clipboard history. Only for
/// tests about the history, which must delete it again.
pub fn write_history(items: Vec<Item>) -> Result<u32, String> {
    if HISTORY_WRITES.fetch_add(1, SeqCst) >= HISTORY_LIMIT {
        return Err(format!(
            "more than {HISTORY_LIMIT} history entries in one run"
        ));
    }
    write(items, Retention::Normal)
}
