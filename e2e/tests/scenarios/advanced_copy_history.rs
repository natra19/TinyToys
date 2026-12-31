//! AP-20 and S7 through the popup: the single history test. Three marker entries, once per
//! finished feature (`TINYTOYS_E2E_HISTORY=1`). No screenshots: the History view lists the
//! user's own items.

use e2e::{App, Window, wait_until};
use tt_win::clipboard::{Item, sequence_number};
use tt_win::test_support::{EditKind, write_history};

use crate::advanced_copy::*;
use crate::common::VK_ENTER;
use crate::history::{
    ForgetOnDrop, history_allowed, history_enabled, history_has_room, marker_ids,
};

const VK_DOWN: u16 = 0x28;
const VK_RIGHT: u16 = 0x27;

/// Writes one marker and waits until the history has `count` of them.
fn remember(items: Vec<Item>, count: usize) {
    write_history(items).expect("history write");
    wait_until("the marker in the history", || marker_ids().len() == count);
}

/// The history view, which the popup opens on, filtered to `filter`, which must leave only
/// markers.
#[track_caller]
fn filtered(bench: &Bench, popup: &Window, filter: &str, rows: usize) {
    popup.element("popup-filter");
    popup.type_text(&bench.desk, filter);
    wait_until(&format!("{rows} rows for the filter"), || {
        popup
            .try_element(&format!("popup-history-{}", rows - 1))
            .is_some()
            && popup
                .try_element(&format!("popup-history-{rows}"))
                .is_none()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ap20_older_items_from_the_history() {
    let Some(bench) = Bench::new("AP-20") else {
        return;
    };
    if !history_allowed(&bench.desk) {
        return;
    }
    if !history_enabled() {
        bench.desk.skip("the clipboard history is off");
        return;
    }
    if !history_has_room(&bench.desk, 3) {
        return;
    }
    let app = App::launch("AP-20", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    let _forget = ForgetOnDrop;
    remember(vec![Item::Text("TT-AP20 Một".into())], 1);
    let rich = vec![Item::Text("TT-AP20 hai".into()), html("<b>TT-AP20 hai</b>")];
    remember(rich, 2);
    remember(vec![Item::Text("TT-AP20 ba".into())], 3);
    put(vec![Item::Text("current".into())]);
    let before = formats();

    // case and diacritics are ignored; the oldest is pasted as it was
    let popup = bench.popup(&app, &target);
    filtered(&bench, &popup, "tt-ap20 mot", 1);
    bench.key(&popup, VK_ENTER);
    wait_text(&target, "TT-AP20 Một");
    wait_restored(&before);
    bench.settle();

    // newest first: the third of three rows is the oldest
    target.set_text("");
    let popup = bench.popup(&app, &target);
    filtered(&bench, &popup, "tt-ap20", 3);
    bench.key(&popup, VK_DOWN);
    bench.key(&popup, VK_DOWN);
    bench.key(&popup, VK_ENTER);
    wait_text(&target, "TT-AP20 Một");
    wait_restored(&before);
    bench.settle();

    // another format of an HTML item
    target.set_text("");
    let popup = bench.popup(&app, &target);
    filtered(&bench, &popup, "tt-ap20 hai", 1);
    bench.key(&popup, VK_RIGHT);
    popup.element("popup-format-markdown");
    popup.element("popup-history-0-formats");
    assert!(popup.try_element("popup-history-1").is_none());
    popup.click(&bench.desk, "popup-format-markdown");
    wait_text(&target, "**TT-AP20 hai**");
    wait_restored(&before);
    bench.settle();

    let sequence = sequence_number();
    assert_eq!(marker_ids().len(), 3, "a paste added a history entry");
    assert_untouched(sequence);
}
