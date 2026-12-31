//! SC-E04: box, Hide and text, then `Ctrl+S`: the file in the data folder holds them.

use std::fs;

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;
use tt_win::test_support::type_text;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier};
use crate::common::VK_ESCAPE;

const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};
const fn letter(c: u8) -> u16 {
    c as u16
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e04_annotate_and_save() {
    let Some(desk) = Desk::acquire("SC-E04") else {
        return;
    };
    let app = launch("SC-E04");
    let scene = Scene::open();

    start(&desk, &app, &scene);
    drag(&desk, &app, scene.at(0, 0), scene.at(199, 139));
    key(&desk, &app, Modifiers::NONE, letter(b'A'));
    chrome_with(&app, "cap-tool-arrow");

    key(&desk, &app, Modifiers::NONE, letter(b'R'));
    drag(&desk, &app, scene.at(10, 10), scene.at(60, 50));
    key(&desk, &app, Modifiers::NONE, letter(b'B'));
    drag(&desk, &app, scene.at(100, 10), scene.at(160, 50));
    key(&desk, &app, Modifiers::NONE, letter(b'T'));
    click_overlay(&desk, &app, scene.at(20, 80));
    let text = chrome_with(&app, "cap-text");
    text.activate(&desk);
    type_text(&desk.session, &text.target(), "Vi\u{1ec7}t").expect("typed");
    wait_until("the text in the box", || {
        text.try_element("cap-text")
            .and_then(|e| e.value())
            .as_deref()
            == Some("Vi\u{1ec7}t")
    });
    text.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_until("the text box gone", || {
        text.try_element("cap-text").is_none()
    });
    key(&desk, &app, CTRL, letter(b'S'));
    wait_gone(&app);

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
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .expect("a picture");
    let mut bytes = vec![0; reader.output_buffer_size().expect("small")];
    let info = reader.next_frame(&mut bytes).expect("pixels");
    assert_eq!((info.width, info.height), (200, 140));
    let pixel = |x: usize, y: usize| {
        let at = (y * 200 + x) * 4;
        (bytes[at], bytes[at + 1], bytes[at + 2])
    };
    let background = (59, 122, 25);
    assert_eq!(pixel(130, 30), (0x11, 0x14, 0x18), "hidden");
    assert_ne!(pixel(10, 30), background, "the box");
    assert_eq!(pixel(180, 130), background);
    let drawn_text = (20..80).any(|x| (80..100).any(|y| pixel(x, y) != background));
    assert!(drawn_text, "the text is in the file");
    assert_log_private(&app);
    assert_no_modifier();
}
