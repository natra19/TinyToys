//! AP-01 to AP-07 and AP-16: direct paste, restore, held keys, errors and JSON.

use std::time::Duration;

use e2e::{App, wait_for, wait_until};
use tt_win::clipboard::{Item, sequence_number};
use tt_win::input::Modifiers;
use tt_win::test_support::{ClipboardHolder, EditKind, HeldKeys};

use crate::advanced_copy::*;

const RICH: &str = "<p><b>Xin chào</b> <i>thế giới</i></p>";
/// The same Vietnamese letters composed and decomposed.
const MIXED: &str = "Ti\u{1ebf}ng Vie\u{302}\u{323}t 漢字";

#[test]
#[ignore = "uses the real desktop"]
fn ap01_plain_text_from_formatted_text() {
    let Some(bench) = Bench::new("AP-01") else {
        return;
    };
    let app = App::launch("AP-01", &settings(""));
    let target = bench.target(EditKind::RichEdit);
    let rtf = br"{\rtf1\ansi {\b rich}}".to_vec();
    put(vec![
        Item::Text(MIXED.into()),
        html(&format!("<b>{MIXED}</b>")),
        Item::Rtf(rtf),
    ]);
    let before = formats();
    bench.hotkey_in(&target, PLAIN);
    // code points unchanged: a composed or decomposed result would differ
    wait_text(&target, MIXED);
    wait_restored(&before);
    assert!(!clipboard_private(), "public content became private");
    drop(app);
}

#[test]
#[ignore = "uses the real desktop"]
fn ap02_markdown_from_html() {
    let Some(bench) = Bench::new("AP-02") else {
        return;
    };
    let _app = App::launch("AP-02", &settings(""));
    let target = bench.target(EditKind::Edit);
    let source = "<h1>Title</h1><p>Some <em>soft</em> and <strong>bold</strong> \
                  <a href=\"https://example.com/\">link</a>.</p><ul><li>one</li><li>hai ế</li></ul>\
                  <script>alert(1)</script><style>p{}</style>";
    put(vec![Item::Text("ignored".into()), html(source)]);
    bench.hotkey_in(&target, MARKDOWN);
    wait_text(
        &target,
        "# Title\n\nSome *soft* and **bold** [link](https://example.com/).\n\n- one\n- hai ế",
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn ap03_held_modifiers_delay_or_stop_the_paste() {
    let Some(bench) = Bench::new("AP-03") else {
        return;
    };
    let app = App::launch("AP-03", &settings(""));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("held".into())]);
    let before = formats();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let handle = target.target().expect("target");
    let hold = || HeldKeys::press(&bench.desk.session, &handle, shift).expect("hold Shift");

    // released in time: nothing is sent while held, then exactly one paste.
    // The busy clipboard delays the app until Shift is down; pressed later, Shift can land
    // between the app's wait and its Ctrl+V.
    let busy = hold_clipboard(Duration::from_millis(250));
    bench.hotkey_in(&target, PLAIN);
    let held = hold();
    let_pass(Duration::from_millis(400));
    assert_eq!(target.text(), "", "pasted while Shift was held");
    drop(held);
    drop(busy);
    wait_text(&target, "held");
    wait_restored(&before);
    bench.settle();

    // held too long: nothing is sent, the result waits on the clipboard
    target.set_text("");
    bench.hotkey_in(&target, PLAIN);
    let held = hold();
    wait_notice(&app, "Keys still held. Press Ctrl+V to paste.");
    drop(held);
    assert_eq!(target.text(), "");
    assert_eq!(clipboard_text().as_deref(), Some("held"));
}

#[test]
#[ignore = "uses the real desktop"]
fn ap04_focus_returns_to_the_target() {
    let Some(bench) = Bench::new("AP-04") else {
        return;
    };
    let app = App::launch("AP-04", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    let handle = target.target().expect("target");
    put(vec![Item::Text("focus".into())]);

    let popup = bench.popup_on_current(&app, &target);
    bench.key(&popup, crate::common::VK_ENTER);
    wait_text(&target, "focus");
    wait_popup_closed(&app);
    assert!(handle.is_foreground(), "the target lost the focus");
    bench.settle();

    target.set_text("");
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "focus");
    assert!(handle.is_foreground());
    bench.settle();

    // Escape gives the focus back and changes nothing
    target.set_text("");
    let sequence = sequence_number();
    let popup = bench.popup(&app, &target);
    bench.key(&popup, crate::common::VK_ESCAPE);
    wait_popup_closed(&app);
    wait_until("the focus to return after Escape", || {
        handle.is_foreground()
    });
    assert_untouched(sequence);
    assert_eq!(target.text(), "");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap05a_clipboard_is_restored_format_for_format() {
    let Some(bench) = Bench::new("AP-05a") else {
        return;
    };
    let _app = App::launch("AP-05a", &settings(""));
    let target = bench.target(EditKind::Edit);
    put(vec![
        Item::Text("Xin chào thế giới".into()),
        html(RICH),
        Item::Rtf(br"{\rtf1 x}".to_vec()),
        raw("TinyToys e2e custom", &[1, 2, 3, 0, 4]),
    ]);
    let before = formats();
    let sequence = sequence_number();
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "Xin chào thế giới");
    wait_until("the restore", || sequence_number() > sequence + 1);
    wait_restored(&before);
    assert!(!clipboard_private());
}

#[test]
#[ignore = "uses the real desktop"]
fn ap05b_restore_off_keeps_the_result() {
    let Some(bench) = Bench::new("AP-05b") else {
        return;
    };
    let _app = App::launch("AP-05b", &settings("restore_clipboard = false\n"));
    let target = bench.target(EditKind::Edit);
    // private, so that the lasting result does not enter the user's history
    put_private(vec![Item::Text("stays".into()), html("<b>stays</b>")]);
    let before = formats();
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "stays");
    let_pass(Duration::from_millis(1500));
    assert!(formats() != before, "the original came back");
    assert_eq!(clipboard_text().as_deref(), Some("stays"));
    assert!(clipboard_private(), "the flags were lost");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap05c_a_newer_write_is_not_overwritten() {
    let Some(bench) = Bench::new("AP-05c") else {
        return;
    };
    let _app = App::launch("AP-05c", &settings("restore_delay_ms = 3000\n"));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("first".into())]);
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "first");
    put(vec![Item::Text("newer".into())]);
    let sequence = sequence_number();
    let_pass(Duration::from_millis(4500));
    assert_untouched(sequence);
    assert_eq!(clipboard_text().as_deref(), Some("newer"));
}

#[test]
#[ignore = "uses the real desktop"]
fn ap05d_an_unfaithful_clipboard_warns_and_cancels() {
    let Some(bench) = Bench::new("AP-05d") else {
        return;
    };
    let app = App::launch("AP-05d", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    // a private format range cannot be copied; private content keeps out of the history
    let unfaithful = Item::Raw {
        format: 0x0200,
        data: vec![1; 8],
    };
    put_private(vec![Item::Text("fragile".into()), unfaithful]);
    let sequence = sequence_number();
    bench.hotkey_in(&target, PLAIN);
    wait_notice(
        &app,
        "Can't keep your clipboard. Use the popup to paste anyway.",
    );
    assert_untouched(sequence);
    assert_eq!(target.text(), "");

    let popup = bench.popup(&app, &target);
    popup.element("popup-warning");
    assert_untouched(sequence);
    bench.assert_on_current(&popup);
    bench.key(&popup, crate::common::VK_ENTER);
    wait_text(&target, "fragile");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap06_empty_clipboard_gives_a_message() {
    let Some(bench) = Bench::new("AP-06") else {
        return;
    };
    let app = App::launch("AP-06", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    tt_win::clipboard::clear(tt_win::clipboard::READ_TIMEOUT).expect("clear");
    let sequence = sequence_number();
    bench.hotkey_in(&target, PLAIN);
    wait_notice(&app, "Clipboard is empty.");
    let popup = bench.popup_on_current(&app, &target);
    wait_until("the message in the popup", || {
        popup.shows("Clipboard is empty.")
    });
    assert!(popup.try_element("popup-format-plain-text").is_none());
    bench.key(&popup, crate::common::VK_ESCAPE);
    wait_popup_closed(&app);
    assert_untouched(sequence);
    assert_eq!(target.text(), "");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap07_locked_clipboard_is_retried_then_reported() {
    let Some(bench) = Bench::new("AP-07") else {
        return;
    };
    let app = App::launch("AP-07", &settings(""));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("locked".into())]);
    let before = formats();

    let holder = hold_clipboard(Duration::from_millis(250));
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "locked");
    drop(holder);
    wait_restored(&before);

    target.set_text("");
    // the result can equal the original: only the delay tells that the restore has happened
    bench.settle();
    let sequence = sequence_number();
    let holder = hold_clipboard(Duration::from_millis(2500));
    bench.hotkey_in(&target, PLAIN);
    wait_notice(&app, "Clipboard is busy. Try again.");
    // the UI still answers while the clipboard is held
    app.open_settings().element("nav-overview");
    drop(holder);
    assert_untouched(sequence);
    assert_eq!(target.text(), "");
}

/// The holder cannot start while another program has the clipboard open for a moment.
fn hold_clipboard(time: Duration) -> ClipboardHolder {
    wait_for("a helper to hold the clipboard", || {
        ClipboardHolder::hold(time).ok()
    })
}

/// JSON by direct hotkey: the input text and the value expected.
fn json_cases() -> Vec<(&'static str, serde_json::Value)> {
    use serde_json::json;
    let table = json!([["id", "name"], ["007", "An, B"]]);
    vec![
        (
            "<r a=\"1\"><i>x</i><i>y</i></r>",
            json!({"r": {"@a": "1", "i": ["x", "y"]}}),
        ),
        ("id,name\r\n007,\"An, B\"", table.clone()),
        ("id;name\r\n007;\"An, B\"", table.clone()),
        ("id\tname\r\n007\tAn, B", table.clone()),
        ("sep=|\r\nid|name\r\n007|An, B", table),
        ("một\r\nhai", json!(["một", "hai"])),
    ]
}

#[test]
#[ignore = "uses the real desktop"]
fn ap16_json_for_each_kind_of_text() {
    let Some(bench) = Bench::new("AP-16") else {
        return;
    };
    let app = App::launch("AP-16", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    // valid JSON is kept byte for byte
    let kept = "{\"n\": 7e0, \"long\": 123456789012345678901234567890}";
    put(vec![Item::Text(kept.into())]);
    let before = formats();
    bench.hotkey_in(&target, JSON);
    wait_text(&target, kept);
    wait_restored(&before);
    bench.settle();

    for (at, (input, expected)) in json_cases().into_iter().enumerate() {
        put(vec![Item::Text(input.into())]);
        let before = formats();
        target.set_text("");
        bench.hotkey_in(&target, JSON);
        wait_until(&format!("JSON case {at}"), || {
            serde_json::from_str::<serde_json::Value>(&target.text())
                .is_ok_and(|value| value == expected)
        });
        wait_restored(&before);
        bench.settle();
    }

    // the same through the popup, where JSON is the second format of plain text
    put(vec![Item::Text("a,b\r\n1,2".into())]);
    target.set_text("");
    let popup = bench.popup_on_current(&app, &target);
    popup.click(&bench.desk, "popup-format-json");
    wait_until("JSON from the popup", || {
        serde_json::from_str::<serde_json::Value>(&target.text())
            .is_ok_and(|value| value == serde_json::json!([["a", "b"], ["1", "2"]]))
    });
}

/// The second press comes while the first run still waits to restore.
#[test]
#[ignore = "uses the real desktop"]
fn ap01_two_quick_pastes_both_arrive() {
    let Some(bench) = Bench::new("AP-01-twice") else {
        return;
    };
    let _app = App::launch("AP-01-twice", &settings("restore_delay_ms = 5000\n"));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("ha".into()), html("<b>ha</b>")]);
    let before = formats();
    let start = std::time::Instant::now();
    bench.hotkey_in(&target, PLAIN);
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "haha");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "the second paste sat out the restore delay: {:?}",
        start.elapsed()
    );
    wait_restored(&before);
}
