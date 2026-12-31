//! AP-12 without the popup: the focus moves to another window before Ctrl+V.

use std::time::Duration;

use e2e::{App, tray_menu, wait_for};
use tt_win::clipboard::Item;
use tt_win::test_support::{ClipboardHolder, EditKind};

use crate::advanced_copy::*;

#[test]
#[ignore = "uses the real desktop"]
fn ap12m_a_moved_focus_gets_no_input_and_offers_the_original() {
    let Some(bench) = Bench::new("AP-12m") else {
        return;
    };
    let app = App::launch("AP-12m", &settings(""));
    let other = bench.target(EditKind::Edit);
    let target = bench.target(EditKind::Edit);
    put(vec![
        Item::Text("moved".into()),
        html("<b>moved original</b>"),
    ]);
    let before = formats();
    // a busy clipboard keeps the app retrying while the focus moves
    let busy = wait_for("a helper to hold the clipboard", || {
        ClipboardHolder::hold(Duration::from_millis(400)).ok()
    });
    bench.hotkey_in(&target, PLAIN);
    let_pass(Duration::from_millis(100));
    front(&other);
    wait_notice(&app, "Window changed. Press Ctrl+V to paste.");
    drop(busy);
    assert_eq!(target.text(), "");
    assert_eq!(other.text(), "", "the other window got input");
    assert_eq!(clipboard_text().as_deref(), Some("moved"));
    assert!(formats() != before, "the result is not on the clipboard");
    let Some(menu) = tray_menu(app.pid()) else {
        bench
            .desk
            .skip("the tray menu cannot be reached: restore not verified");
        return;
    };
    menu.item("Restore previous clipboard").invoke();
    wait_restored(&before);
}
