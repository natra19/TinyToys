//! AP-10, AP-12 (failure), AP-18 and AP-19: the popup, private content, failed pastes, quit
//! during a restore, and the shortcuts.

use std::time::Duration;

use e2e::{App, Window, hold_hotkey, tray_menu, wait_until};
use tt_win::clipboard::{Item, sequence_number};
use tt_win::input::Modifiers;
use tt_win::test_support::EditKind;

use crate::advanced_copy::*;
use crate::common::{CHORD, VK_ENTER, VK_ESCAPE, f_key, go_to, saved, wait_value};

const VK_DOWN: u16 = 0x28;
const RESTORE_ITEM: &str = "Restore previous clipboard";
const FORMATS: [&str; 7] = [
    "plain-text",
    "markdown",
    "json",
    "no-line-breaks",
    "txt-file",
    "html-file",
    "png-file",
];

fn offered(popup: &Window) -> Vec<&'static str> {
    FORMATS
        .into_iter()
        .filter(|id| popup.try_element(&format!("popup-format-{id}")).is_some())
        .collect()
}

fn preview(popup: &Window) -> String {
    let element = popup.try_element("popup-preview");
    element.and_then(|e| e.value()).unwrap_or_default()
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&[200; 64]).expect("png data");
    drop(writer);
    bytes
}

#[test]
#[ignore = "uses the real desktop"]
fn ap18_popup_lists_valid_formats_and_works_by_keyboard() {
    let Some(bench) = Bench::new("AP-18") else {
        return;
    };
    let app = App::launch("AP-18", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    let cases: [(Vec<Item>, &[&str]); 4] = [
        (
            vec![Item::Text("one".into())],
            &["plain-text", "json", "txt-file"],
        ),
        (
            vec![Item::Text("a\r\nb".into()), html("<p>a</p><p>b</p>")],
            &[
                "plain-text",
                "markdown",
                "json",
                "no-line-breaks",
                "txt-file",
                "html-file",
            ],
        ),
        (vec![Item::Png(png())], &["png-file"]),
        (vec![Item::Files(vec![std::env::temp_dir()])], &[]),
    ];
    for (items, expected) in cases {
        put(items);
        let sequence = sequence_number();
        let popup = bench.popup_on_current(&app, &target);
        wait_until(&format!("the formats {expected:?}"), || {
            offered(&popup) == expected
        });
        if expected.is_empty() {
            assert!(popup.shows("Nothing to paste in this format."));
        }
        bench.key(&popup, VK_ESCAPE);
        wait_popup_closed(&app);
        assert_untouched(sequence);
    }

    put(vec![Item::Text("dòng một\r\nline two".into())]);
    let before = formats();
    let popup = bench.popup_on_current(&app, &target);
    wait_until("the preview of plain text", || {
        preview(&popup).contains("dòng một")
    });
    let plain = preview(&popup);
    bench.key(&popup, VK_DOWN);
    // the preview may pass through other states before it shows the JSON
    wait_until("the JSON preview", || {
        preview(&popup) != plain && preview(&popup).contains('[')
    });
    bench.key(&popup, VK_ENTER);
    wait_until("JSON to be pasted", || target.text().starts_with('['));
    wait_restored(&before);

    // a second paste after the restore offers the same; a digit pastes
    target.set_text("");
    let popup = bench.popup_on_current(&app, &target);
    assert_eq!(
        offered(&popup),
        ["plain-text", "json", "no-line-breaks", "txt-file"]
    );
    bench.key(&popup, u16::from(b'3'));
    wait_text(&target, "dòng một line two");
    wait_popup_closed(&app);
    wait_restored(&before);

    // losing the focus closes it and changes nothing
    let sequence = sequence_number();
    bench.popup(&app, &target);
    front(&target);
    wait_popup_closed(&app);
    assert_untouched(sequence);
}

/// Files under the app's data folder that hold `marker`.
fn files_holding(folder: &std::path::Path, marker: &str) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                files_holding(&path, marker)
            } else {
                let bytes = std::fs::read(path).unwrap_or_default();
                usize::from(String::from_utf8_lossy(&bytes).contains(marker))
            }
        })
        .sum()
}

#[test]
#[ignore = "uses the real desktop"]
fn ap10_private_content_is_not_previewed_stored_or_logged() {
    let Some(bench) = Bench::new("AP-10") else {
        return;
    };
    let app = App::launch("AP-10", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    let secret = "TT-SECRET-7f3a";
    put_private(vec![
        Item::Text(secret.into()),
        html(&format!("<b>{secret}</b>")),
    ]);
    let before = formats();

    let popup = bench.popup(&app, &target);
    // private content opens on Current by itself
    wait_until("the formats", || offered(&popup).contains(&"plain-text"));
    let shown = offered(&popup);
    assert!(!shown.iter().any(|f| f.ends_with("-file")), "{shown:?}");
    let_pass(Duration::from_millis(700));
    assert!(!preview(&popup).contains(secret), "previewed");
    assert!(!popup.shows(secret), "shown in the popup");
    bench.assert_on_current(&popup);
    bench.key(&popup, VK_ENTER);
    wait_text(&target, secret);
    wait_restored(&before);
    assert!(clipboard_private(), "the flags were not kept");

    // a failed paste of private content restores at once and keeps no copy
    let popup = bench.popup(&app, &target);
    drop(target);
    bench.assert_on_current(&popup);
    bench.key(&popup, VK_ENTER);
    wait_notice(&app, "Couldn't paste private content.");
    wait_restored(&before);
    assert!(clipboard_private());
    if let Some(menu) = tray_menu(app.pid()) {
        menu.item("Quit");
        assert!(!menu.has_item(RESTORE_ITEM), "a private copy is offered");
    }
    assert_eq!(files_holding(app.data_dir(), secret), 0, "stored or logged");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap12f_a_closed_target_leaves_the_result_and_offers_the_original() {
    let Some(bench) = Bench::new("AP-12f") else {
        return;
    };
    let app = App::launch("AP-12f", &settings("")).without_screenshots();
    let target = bench.target(EditKind::Edit);
    put(vec![
        Item::Text("kept".into()),
        html("<b>kept original</b>"),
    ]);
    let before = formats();
    let popup = bench.popup_on_current(&app, &target);
    drop(target);
    bench.key(&popup, VK_ENTER);
    wait_notice(&app, "Window changed. Press Ctrl+V to paste.");
    assert_eq!(clipboard_text().as_deref(), Some("kept"));
    assert!(formats() != before, "the result is not on the clipboard");
    let Some(menu) = tray_menu(app.pid()) else {
        bench
            .desk
            .skip("the tray menu cannot be reached: restore not verified");
        return;
    };
    menu.item(RESTORE_ITEM).invoke();
    wait_restored(&before);
}

#[test]
#[ignore = "uses the real desktop"]
fn ap05q_quit_during_the_restore_delay_restores() {
    let Some(bench) = Bench::new("AP-05q") else {
        return;
    };
    let app = App::launch("AP-05q", &settings("restore_delay_ms = 5000\n"));
    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("original".into()), html("<b>original</b>")]);
    let before = formats();
    bench.hotkey_in(&target, PLAIN);
    wait_text(&target, "original");
    let pasted = std::time::Instant::now();
    let Some(menu) = tray_menu(app.pid()) else {
        bench.desk.skip("the tray menu cannot be reached");
        return;
    };
    let quit = menu.item("Quit");
    let pending = formats() != before;
    quit.invoke();
    wait_until("the app to quit", || app.has_ended());
    if !pending || pasted.elapsed() >= Duration::from_secs(5) {
        bench
            .desk
            .skip("Quit came too late to meet the restore delay");
        return;
    }
    assert!(formats() == before, "the original was not put back");
}

#[test]
#[ignore = "uses the real desktop"]
fn ap19_fallback_change_and_release_of_the_shortcuts() {
    let Some(bench) = Bench::new("AP-19") else {
        return;
    };
    let hold = |ctrl, key| {
        let modifiers = Modifiers {
            ctrl,
            alt: true,
            shift: !ctrl,
            win: false,
        };
        hold_hotkey(modifiers, u16::from(key))
    };
    let _default = hold(false, b'V');
    let Some(probe) = hold(true, b'V') else {
        bench.desk.skip("another program owns Ctrl+Alt+V");
        return;
    };
    drop(probe);
    let text = settings("").replace("\"Ctrl+Alt+Shift+F1\"", "\"Alt+Shift+V\"");
    let app = App::launch("AP-19", &text).without_screenshots();
    assert!(hold(true, b'V').is_none(), "no fallback registered");

    let window = app.open_settings();
    window.activate(&bench.desk);
    let keys = "shortcut-paste-popup-keys";
    go_to(&bench.desk, &window, "nav-advanced-copy", keys);
    wait_until("the fallback to be named", || {
        window.shows("Using Ctrl+Alt+V")
    });
    window.click(&bench.desk, keys);
    wait_value(&window, keys, "Recording");
    wait_until("the recorder to have the focus", || {
        window.element(keys).has_focus()
    });
    window.press(&bench.desk, CHORD, f_key(11));
    wait_until("the new shortcut to be saved", || {
        saved(&app, "advanced_copy", "popup_hotkey").as_deref() == Some("Ctrl+Alt+Shift+F11")
    });
    wait_until("the fallback to be released", || hold(true, b'V').is_some());

    let target = bench.target(EditKind::Edit);
    put(vec![Item::Text("x".into())]);
    bench.hotkey_in(&target, 11);
    let popup = e2e::wait_for("the popup on the new shortcut", || {
        popup_of(&app).filter(|popup| popup.target().is_foreground())
    });
    bench.key(&popup, VK_ESCAPE);
    wait_popup_closed(&app);

    window.activate(&bench.desk);
    window.click(&bench.desk, "switch-advanced-copy");
    wait_until("every shortcut to be released", || {
        [2, 3, 4, 11]
            .into_iter()
            .all(|number| hold_hotkey(CHORD, f_key(number)).is_some())
    });
}
