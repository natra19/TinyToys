//! SC-E13: the edit window draws at once, resizes, looks around with the hand, and `Ctrl+S`
//! saves the picture at its new size.

use std::fs;

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;
use tt_win::test_support::hold_button;
use tt_win::window_style::Point;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier};

const VK_RETURN: u16 = 0x0D;
const KEY_E: u16 = 0x45;
const KEY_G: u16 = 0x47;
const KEY_S: u16 = 0x53;

#[test]
#[ignore = "uses the real desktop"]
fn sc_e13_edit_window() {
    let Some(desk) = Desk::acquire("SC-E13") else {
        return;
    };
    let app = launch("SC-E13");
    let scene = Scene::open();

    start(&desk, &app, &scene);
    drag(&desk, &app, scene.at(0, 0), scene.at(199, 139));
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::NONE, KEY_E);
    let editor = chrome_with(&app, "cap-preview");
    editor.activate(&desk);
    wait_until("the arrow ready", || {
        editor
            .try_element("cap-tool-arrow")
            .and_then(|e| e.toggled())
            == Some(true)
    });
    // the picture is at the top of the canvas, in the middle
    let (x, y, width, _) = editor.element("cap-preview").bounds().expect("the canvas");
    let at = |dx: i32, dy: i32| Point {
        x: x + width / 2 - 100 + dx,
        y: y + dy,
    };
    let stroke = |from: Point, to: Point| {
        point_at(&desk, from);
        let held = hold_button(&desk.session, &editor.target(), from).expect("button");
        point_at(&desk, to);
        drop(held);
    };
    stroke(at(10, 30), at(90, 100));
    wait_until("a step to undo", || {
        editor
            .try_element("cap-undo")
            .is_some_and(|e| e.is_enabled())
    });

    editor.press(&desk, Modifiers::NONE, KEY_S);
    wait_until("the resize panel", || {
        editor.try_element("cap-resize-50").is_some()
    });
    editor.click(&desk, "cap-resize-50");
    editor.press(&desk, Modifiers::NONE, VK_RETURN);
    wait_until("the panel gone", || {
        editor.try_element("cap-resize-50").is_none()
    });
    editor.press(&desk, Modifiers::NONE, KEY_G);
    stroke(at(120, 30), at(160, 60));
    editor.press(&desk, Modifiers::CTRL, KEY_S);

    let folder = app.data_dir().join("Pictures");
    let saved = || {
        let entries = fs::read_dir(&folder).ok()?;
        entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "png"))
    };
    wait_until("the saved file", || saved().is_some());
    let file = fs::File::open(saved().expect("a file")).expect("opens");
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .expect("a picture");
    let info = reader.info();
    assert_eq!((info.width, info.height), (100, 70));
    assert_log_private(&app);
    assert_no_modifier();
}
