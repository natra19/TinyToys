//! SC-E01 region and SC-E03 cancel.

use e2e::{Desk, TIMEOUT, wait_until};
use tt_win::input::Modifiers;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier, keep_clipboard};
use crate::common::{VK_ENTER, VK_ESCAPE};
use crate::history::history_allowed;

#[test]
#[ignore = "uses the real desktop"]
fn sc_e01_region() {
    let Some(desk) = Desk::acquire("SC-E01") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let scene = Scene::open();
    let app = launch("SC-E01");
    let sequence = tt_win::clipboard::sequence_number();

    start(&desk, &app, &scene);
    // across the colours at x 200, both ends included
    drag(&desk, &app, scene.at(190, 20), scene.at(219, 29));
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::NONE, VK_ENTER);
    wait_gone(&app);
    wait_until("the picture on the clipboard", || {
        tt_win::clipboard::sequence_number() != sequence
    });

    let content = tt_win::clipboard::read(TIMEOUT).expect("clipboard");
    let dib = content.image.and_then(|image| image.dib).expect("a bitmap");
    let (width, height, pixels) = dib_pixels(&dib);
    assert_eq!((width, height), (30, 10));
    let expected = |x: usize| match x + 190 {
        x if x < 200 => (59, 122, 25),
        x if x < 210 => (193, 87, 46),
        _ => (93, 47, 139),
    };
    for (at, pixel) in pixels.iter().enumerate() {
        assert_eq!(*pixel, expected(at % 30), "pixel {at}");
    }
    assert_eq!(scene.canvas.received().1, 0, "a click reached the window");
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e03_cancel() {
    let Some(desk) = Desk::acquire("SC-E03") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let scene = Scene::open();
    let app = launch("SC-E03");
    let sequence = tt_win::clipboard::sequence_number();

    start(&desk, &app, &scene);
    key(&desk, &app, Modifiers::NONE, VK_ESCAPE);
    wait_gone(&app);
    scene.wait_front();

    // with a selection: one step back, then closed
    start(&desk, &app, &scene);
    drag(&desk, &app, scene.at(20, 20), scene.at(120, 90));
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::NONE, VK_ESCAPE);
    chrome_with(&app, "cap-mode-region");
    key(&desk, &app, Modifiers::NONE, VK_ESCAPE);
    wait_gone(&app);

    // another window takes the focus
    start(&desk, &app, &scene);
    scene.front(&desk);
    wait_gone(&app);

    // switching the tool off
    let window = app.open_settings();
    start(&desk, &app, &scene);
    window.element("switch-screen-capture").toggle();
    wait_gone(&app);

    assert_eq!(tt_win::clipboard::sequence_number(), sequence);
    assert_log_private(&app);
    assert_no_modifier();
}
