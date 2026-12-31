//! AP-11, AP-12 and AP-14: the copy commands that copy something.
//!
//! What the app copies is a normal clipboard entry, so these scenarios add to the user's
//! history. Each needs `TINYTOYS_E2E_HISTORY=1` and room for its entries (nothing of the user's is
//! then pushed out); each runs once per finished feature and deletes each entry as soon as it shows.

use std::time::Duration;

use e2e::{App, wait_until};
use tt_win::clipboard::Item;
use tt_win::test_support::{EditKind, TestWindow};

use crate::advanced_copy::*;
use crate::history::{OwnEntries, history_allowed, history_enabled, history_has_room};

fn select_all(target: &TestWindow, text: &str) {
    target.set_text(text);
    target.select_all();
}

struct Copies<'a> {
    bench: &'a Bench,
    app: &'a App,
    target: &'a TestWindow,
    own: &'a OwnEntries,
}

impl Copies<'_> {
    /// Appends and deletes the new entry at once.
    #[track_caller]
    fn append_and_forget(&self, text: &str, collected: &str, count: u32) {
        self.append(text, collected, count);
        self.own.forget_next();
    }

    /// Appends the selection and waits for the collection text.
    #[track_caller]
    fn append(&self, text: &str, collected: &str, count: u32) {
        select_all(self.target, text);
        self.bench.hotkey_in(self.target, APPEND);
        wait_until("the collection on the clipboard", || {
            clipboard_text().is_some_and(|now| now.replace("\r\n", "\n") == collected)
        });
        let unit = if count == 1 { "item" } else { "items" };
        wait_notice(self.app, &format!("Collected {count} {unit}"));
    }

    #[track_caller]
    fn join_lines(&self, text: &str, joined: &str) {
        select_all(self.target, text);
        self.bench.hotkey_in(self.target, COPY_JOINED);
        wait_until("the joined text", || {
            clipboard_text().is_some_and(|now| now.replace("\r\n", "\n") == joined)
        });
        self.own.forget_next();
    }
}

/// Runs `steps` if the history can take its `entries` without losing one of the user's.
fn with_history(id: &'static str, entries: usize, steps: impl FnOnce(Copies)) {
    let Some(bench) = Bench::new(id) else {
        return;
    };
    if !history_allowed(&bench.desk) {
        return;
    }
    if !history_enabled() {
        bench.desk.skip("the clipboard history is off");
        return;
    }
    if !history_has_room(&bench.desk, entries) {
        return;
    }
    let app = App::launch(id, &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    let own = OwnEntries::start();
    steps(Copies {
        bench: &bench,
        app: &app,
        target: &target,
        own: &own,
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ap11_append_copy_collects_selections() {
    with_history("AP-11", 2, |copies| {
        copies.append("TT-AP11 một", "TT-AP11 một", 1);
        // nothing is deleted before the end: Windows empties the clipboard with the entry of its
        // current content, which ends the collection
        copies.append("TT-AP11 hai", "TT-AP11 một\nTT-AP11 hai", 2);
        let popup = copies.bench.popup(copies.app, copies.target);
        // the popup opens on History; the count shows there too
        popup.element("popup-collected");
        wait_until("the count in the popup", || {
            popup.shows("2 items collected")
        });
        copies.bench.key(&popup, crate::common::VK_ESCAPE);
        wait_popup_closed(copies.app);
        copies.own.forget_next();
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ap12_append_copy_starts_again() {
    with_history("AP-12", 3, |copies| {
        copies.append_and_forget("TT-AP12 một", "TT-AP12 một", 1);
        // a normal copy in between
        put(vec![Item::Text("someone else".into())]);
        copies.append_and_forget("TT-AP12 ba", "TT-AP12 ba", 1);
        // cleared
        copies.bench.hotkey_in(copies.target, CLEAR);
        let_pass(Duration::from_millis(500));
        copies.append_and_forget("TT-AP12 bốn", "TT-AP12 bốn", 1);
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ap14_copy_without_line_breaks() {
    with_history("AP-14", 1, |copies| {
        copies.join_lines(
            "TT-AP14 The quick brown\r\nfox jumps.\r\n\r\n\r\na well-\r\nknown fact\r\n\
             pages 3 -\r\n5",
            "TT-AP14 The quick brown fox jumps.\n\na well-known fact pages 3 - 5",
        );
    });
}
