//! Where the keyboard is after each Tab, seen by what Space or an arrow does there.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

use super::export_tests::exporting;
use super::import_tests::Importing;
use crate::module::tests::Setup;
use crate::transfer::tests::POSTMAN;
use crate::ui::TransferData;

fn key(setup: &Setup, text: SharedString) {
    for event in [
        WindowEvent::KeyPressed { text: text.clone() },
        WindowEvent::KeyReleased { text },
    ] {
        setup.ui().window().dispatch_event(event);
    }
    setup.settle();
}

fn press(setup: &Setup, direction: Key, times: usize) {
    setup.turn();
    for _ in 0..times {
        key(setup, direction.into());
        setup.turn();
    }
}

/// Picker and save dialog questions, and copies, so far.
fn counts(setup: &Setup) -> (usize, usize, usize) {
    let desktop = &setup.desktop;
    (
        desktop.picks.borrow().len(),
        desktop.saves.borrow().len(),
        desktop.copies.borrow().len(),
    )
}

fn transfer<T>(setup: &Setup, read: impl FnOnce(&TransferData<'_>) -> T) -> T {
    read(&setup.ui().global::<TransferData<'_>>())
}

#[test]
fn tab_and_shift_tab_visit_each_control_of_the_import_dialog() {
    // from the segments: Choose (source), Choose (save in), Cancel, Import, and round
    let stops = ["kinds", "source", "save-in", "cancel", "import", "kinds"];
    for (times, stop) in stops.iter().enumerate() {
        for (direction, times) in [(Key::Tab, times), (Key::Backtab, (5 - times) % 5)] {
            let importing = Importing::new();
            // Import is a stop only with something to import
            importing.choose(1, &importing.file("shop.json", POSTMAN));
            let setup = &importing.setup;
            let before = counts(setup);
            press(setup, direction, times);
            let what = format!("{stop}: {direction:?} x{times}");
            match *stop {
                "kinds" => {
                    let kind = transfer(setup, |t| t.get_kind());
                    key(setup, Key::RightArrow.into());
                    assert_ne!(transfer(setup, |t| t.get_kind()), kind, "{what}");
                }
                "source" | "save-in" => {
                    key(setup, " ".into());
                    assert_eq!(counts(setup).0, before.0 + 1, "{what}");
                    let folder = importing.folder.path().join("chosen");
                    std::fs::create_dir_all(&folder).expect("folder");
                    importing.answer_picker(&folder);
                    let saved = transfer(setup, |t| t.get_save_in()).ends_with("chosen");
                    assert_eq!(saved, *stop == "save-in", "{what}");
                }
                "cancel" => {
                    key(setup, " ".into());
                    assert_eq!(importing.dialog(), 0, "{what}");
                }
                _ => {
                    key(setup, " ".into());
                    assert_eq!(importing.dialog(), 8, "{what}");
                }
            }
        }
    }
}

#[test]
fn tab_visits_each_control_of_the_report() {
    // the report opens on `Open collection`; after it comes the table again
    let stops = ["open", "table", "save", "copy", "close", "open"];
    for (times, stop) in stops.iter().enumerate() {
        for (direction, times) in [(Key::Tab, times), (Key::Backtab, (5 - times) % 5)] {
            let importing = Importing::new();
            importing.choose(1, &importing.file("shop.json", POSTMAN));
            importing.setup.act("imp-run", 0);
            let setup = &importing.setup;
            let before = counts(setup);
            press(setup, direction, times);
            let what = format!("{stop}: {direction:?} x{times}");
            key(setup, " ".into());
            let after = counts(setup);
            let (saved, copied) = (after.1 - before.1, after.2 - before.2);
            let open = importing.dialog() == 0;
            let loaded = setup.data(|d| slint::Model::row_count(&d.get_tree()) > 0);
            let found = match (saved, copied, open, loaded) {
                (1, 0, false, _) => "save",
                (0, 1, false, _) => "copy",
                (0, 0, true, true) => "open",
                (0, 0, true, false) => "close",
                (0, 0, false, _) => "table",
                _ => "?",
            };
            assert_eq!(found, *stop, "{what}");
        }
    }
}

#[test]
fn tab_visits_each_control_of_the_export_dialog() {
    // it opens on Choose
    let stops = [
        "choose", "secrets", "table", "cancel", "export", "format", "choose",
    ];
    for (times, stop) in stops.iter().enumerate() {
        for (direction, times) in [(Key::Tab, times), (Key::Backtab, (6 - times) % 6)] {
            let shop = exporting();
            let setup = &shop.setup;
            setup.act("exp-target", 0);
            let token = setup.desktop.saves.borrow().last().expect("asked").0;
            let path = shop.folder.path().join("out.json");
            setup.reply(super::desktop::Reply::Target {
                token,
                target: Some(Box::new(crate::transfer::tests::At(path.clone()))),
            });
            let before = counts(setup);
            press(setup, direction, times);
            let what = format!("{stop}: {direction:?} x{times}");
            if *stop == "format" {
                key(setup, Key::RightArrow.into());
                assert_eq!(transfer(setup, |t| t.get_format()), 1, "{what}");
                continue;
            }
            key(setup, " ".into());
            let found = if counts(setup).1 > before.1 {
                "choose"
            } else if path.exists() {
                "export"
            } else if shop.dialog() == 0 {
                "cancel"
            } else if transfer(setup, |t| t.get_secrets()) {
                "secrets"
            } else {
                "table"
            };
            assert_eq!(found, *stop, "{what}");
        }
    }
}

#[test]
fn tab_visits_each_control_of_copy_as_curl() {
    // it opens on Cancel
    let stops = ["cancel", "copy", "shell", "secrets", "cancel"];
    for (times, stop) in stops.iter().enumerate() {
        for (direction, times) in [(Key::Tab, times), (Key::Backtab, (4 - times) % 4)] {
            let setup = Setup::opened();
            setup.edit("url", "http://a.test/x");
            setup.act("copy-curl", 0);
            let shell = setup.data(|d| d.get_curl_shell());
            let before = counts(&setup);
            press(&setup, direction, times);
            let what = format!("{stop}: {direction:?} x{times}");
            if *stop == "shell" {
                key(&setup, Key::RightArrow.into());
                assert_ne!(setup.data(|d| d.get_curl_shell()), shell, "{what}");
                continue;
            }
            key(&setup, " ".into());
            let found = if counts(&setup).2 > before.2 {
                "copy"
            } else if setup.data(|d| d.get_dialog()) == 0 {
                "cancel"
            } else if setup.data(|d| d.get_curl_secrets()) {
                "secrets"
            } else {
                "?"
            };
            assert_eq!(found, *stop, "{what}");
        }
    }
}

#[test]
fn tab_goes_from_the_custom_method_to_cancel_and_back() {
    let setup = Setup::opened();
    for (direction, times) in [(Key::Tab, 1), (Key::Tab, 3), (Key::Backtab, 1)] {
        setup.act("custom-method", 0);
        press(&setup, direction, times);
        key(&setup, " ".into());
        assert_eq!(setup.data(|d| d.get_dialog()), 0, "{direction:?} x{times}");
    }
}
