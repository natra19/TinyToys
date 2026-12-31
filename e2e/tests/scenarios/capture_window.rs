//! SC-E02: window mode takes a covered window whole.

use e2e::{Desk, TIMEOUT, wait_until};
use tt_win::input::Modifiers;
use tt_win::screen_pick::probe::Canvas;
use tt_win::window_style::Rect;

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier, keep_clipboard};
use crate::common::VK_ENTER;
use crate::history::history_allowed;

const KEY_2: u16 = 0x32;

#[test]
#[ignore = "uses the real desktop"]
fn sc_e02_covered_window() {
    let Some(desk) = Desk::acquire("SC-E02") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = launch("SC-E02");
    let scene = Scene::open();
    // covers the right half of the test window
    let cover = Rect {
        x: scene.area.x + scene.area.width / 2,
        y: scene.area.y,
        width: scene.area.width / 2,
        height: scene.area.height,
    };
    let _cover = Canvas::open(cover, &[]).expect("a second test window");
    let sequence = tt_win::clipboard::sequence_number();

    start(&desk, &app, &scene);
    key(&desk, &app, Modifiers::NONE, KEY_2);
    click_overlay(&desk, &app, scene.at(20, 20));
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::NONE, VK_ENTER);
    wait_gone(&app);
    wait_until("the picture on the clipboard", || {
        tt_win::clipboard::sequence_number() != sequence
    });

    let content = tt_win::clipboard::read(TIMEOUT).expect("clipboard");
    let dib = content.image.and_then(|image| image.dib).expect("a bitmap");
    let (width, height, pixels) = dib_pixels(&dib);
    assert_eq!(
        (width as i32, height as i32),
        (scene.area.width, scene.area.height)
    );
    // under the cover, the window's own colour
    let at = (100 * width + 300) as usize;
    assert_eq!(pixels[at], (93, 47, 139));
    assert_log_private(&app);
    assert_no_modifier();
}
