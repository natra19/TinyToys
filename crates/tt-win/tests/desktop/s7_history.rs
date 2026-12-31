//! S7, and "own writes add no history entry". Only marker items are read out,
//! reported or deleted.

use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use tt_win::clipboard::{self, Item, READ_TIMEOUT, cf_html};
use tt_win::clipboard_history::{self as history, HistoryEntry, HistoryError, ItemKind};
use tt_win::test_support::{EditKind, OwnWindow, TestWindow, WindowOptions, skip, write_history};

use crate::common::{desktop, report, write_hidden};

const TIMEOUT: Duration = Duration::from_secs(5);
/// Time the history service gets to take in a write.
const SETTLE: Duration = Duration::from_millis(1200);

fn ids() -> HashSet<String> {
    history::list(TIMEOUT)
        .expect("list")
        .into_iter()
        .map(|e| e.id)
        .collect()
}

/// New entries since `before` that carry a test marker, or are the test image.
fn mine(before: &HashSet<String>) -> Vec<HistoryEntry> {
    history::list(TIMEOUT)
        .expect("list")
        .into_iter()
        .filter(|e| !before.contains(&e.id))
        .filter(|e| match &e.preview {
            Some(text) => text.contains("TT-MARK"),
            None => e.kind == ItemKind::Image,
        })
        .collect()
}

fn normal(items: Vec<Item>) {
    write_history(items).expect("history write");
    thread::sleep(SETTLE);
}

fn image() -> Vec<Item> {
    let mut dib = 40u32.to_le_bytes().to_vec();
    for value in [7u32, 5, 1 | 32 << 16, 0, 140, 0, 0, 0, 0] {
        dib.extend_from_slice(&value.to_le_bytes());
    }
    dib.extend((0u8..140).map(|i| i.wrapping_mul(13)));
    vec![Item::Dib(dib)]
}

#[test]
#[ignore = "adds 3 entries to the user's clipboard history; run once per finished feature"]
fn s7_history_and_own_writes() {
    if std::env::var_os("TT_HISTORY_TEST").is_none() {
        return skip("S7: set TT_HISTORY_TEST=1; it adds 3 clipboard history entries");
    }
    let Some(_desktop) = desktop() else { return };
    match history::is_enabled(TIMEOUT) {
        Ok(true) => {}
        other => return skip(&format!("S7: clipboard history is not on ({other:?})")),
    }
    let window = OwnWindow::open().expect("own window");
    assert!(window.focus(), "own window not in front");
    remove_leftovers();
    let before = ids();

    write_hidden(vec![Item::Text("TT-MARK hidden".into())]);
    let snapshot = clipboard::snapshot(READ_TIMEOUT).expect("snapshot");
    clipboard::restore(&snapshot, None, READ_TIMEOUT).expect("restore");
    thread::sleep(SETTLE);
    let added = mine(&before).len();
    report(&format!(
        "S5 temporary write + restore: {added} new history entries"
    ));
    assert_eq!(added, 0);

    normal(vec![Item::Text("TT-MARK history text".into())]);
    let html = cf_html("<b>TT-MARK history html</b>");
    normal(vec![
        Item::Text("TT-MARK history html".into()),
        Item::Html(html),
    ]);
    normal(image());
    assert!(window.focus(), "own window lost focus");
    let entries = mine(&before);
    for entry in &entries {
        let content = history::read_item(&entry.id, TIMEOUT).expect("read item");
        report(&format!(
            "S7 own window focused: {:?} listed; text={} html={} bitmap={}",
            entry.kind,
            content.text.is_some(),
            content.html.is_some(),
            content.bitmap.as_ref().is_some_and(|b| !b.is_empty()),
        ));
    }
    let kinds: Vec<ItemKind> = entries.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [ItemKind::Image, ItemKind::Html, ItemKind::Text],
        "newest first"
    );

    other_focus(&entries[0].id);
    for entry in &entries {
        history::delete(&entry.id, TIMEOUT).expect("delete own marker");
    }
    let gone = history::read_item(&entries[0].id, TIMEOUT);
    assert!(matches!(gone, Err(HistoryError::Removed)), "{gone:?}");
    report("S7 deleted markers; reading a deleted id gives Removed");
}

/// What happens while another process has the focus.
fn other_focus(id: &str) {
    let other = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("window");
    assert!(other.focus());
    let list = history::list(TIMEOUT)
        .map(|_| "ok")
        .map_err(|e| e.to_string());
    let item = history::read_item(id, TIMEOUT)
        .map(|_| "ok")
        .map_err(|e| e.to_string());
    report(&format!(
        "S7 another process focused: list = {list:?}, read = {item:?}"
    ));
}

/// Markers left by this or earlier tests (native copies in RichEdit and Chrome).
fn remove_leftovers() {
    let mut removed = 0;
    for entry in history::list(TIMEOUT).expect("list") {
        if entry.preview.is_some_and(|t| t.starts_with("TT-MARK")) {
            removed += usize::from(history::delete(&entry.id, TIMEOUT).is_ok());
        }
    }
    report(&format!(
        "cleanup: removed {removed} marker entries from earlier tests"
    ));
}
