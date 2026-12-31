//! SC-E08 card and pin, SC-E09 a QR code on screen.
//!
//! Neither writes the clipboard: E08 saves to the data folder, E09 only reads.

use e2e::{App, Desk, TIMEOUT, wait_until, windows_of};
use tt_win::focus::Target;
use tt_win::input::{Modifiers, wait_modifiers_released};
use tt_win::monitors::displays;
use tt_win::screen_pick::probe::{Canvas, Patch};
use tt_win::test_support::{chord, hold_button};
use tt_win::window_style::{Point, Rect, window_rect};

use crate::capture_support::*;
use crate::color_picker_support::{Scene, assert_no_modifier};
use crate::common::{CHORD, VK_ESCAPE, f_key};

const KEY_P: u16 = 0x50;
const KEY_S: u16 = 0x53;
const KEY_T: u16 = 0x54;
const ADDRESS: &str = "https://example.org/menu";
/// Screen pixels a module of the test code.
const MODULE: i32 = 6;

#[track_caller]
fn gone(app: &App, id: &str) {
    wait_until(&format!("no window with {id}"), || {
        windows_of(app.pid())
            .iter()
            .all(|w| w.try_element(id).is_none())
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e08_card_and_pin() {
    let Some(desk) = Desk::acquire("SC-E08") else {
        return;
    };
    // the card never takes the keyboard by itself: its hotkey opens it with the keyboard
    let scene = Scene::open();
    let app = launch_with("SC-E08", "card_hotkey = \"Ctrl+Alt+Shift+F12\"\n");

    start(&desk, &app, &scene);
    drag(&desk, &app, scene.at(10, 10), scene.at(310, 170));
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::CTRL, KEY_S);
    wait_gone(&app);

    chrome_with(&app, "cap-card");
    scene.front(&desk);
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    chord(&desk.session, &scene.target(), CHORD, f_key(12)).expect("card hotkey");
    let card = chrome_with(&app, "cap-card");
    wait_until("the card to have the keyboard", || {
        card.target().is_foreground()
    });
    card.press(&desk, Modifiers::NONE, KEY_P);
    let pin = chrome_with(&app, "cap-pinned");
    gone(&app, "cap-card");
    let rect = || window_rect(pin.handle()).expect("the pin");

    let before = rect();
    let middle = Point {
        x: before.x + before.width / 2,
        y: before.y + before.height - 20,
    };
    let to = Point {
        x: middle.x + 60,
        y: middle.y - 40,
    };
    pin.activate(&desk);
    let held = hold_button(&desk.session, &pin.target(), middle).expect("button");
    point_at(&desk, to);
    drop(held);
    wait_until("the pin to follow the pointer", || {
        (rect().x - before.x, rect().y - before.y) == (60, -40)
    });

    pin.press(&desk, Modifiers::NONE, VK_ESCAPE);
    gone(&app, "cap-pinned");
    assert_log_private(&app);
    assert_no_modifier();
}

/// A window with a QR code of [`ADDRESS`], bottom left of the primary monitor.
fn code_window() -> (Canvas, Rect) {
    let code = qrcode::QrCode::new(ADDRESS).expect("encodable");
    let (side, colours) = (code.width() as i32, code.to_colors());
    let size = (side + 8) * MODULE;
    let work = displays()
        .expect("monitors")
        .into_iter()
        .find(|d| d.primary)
        .expect("a primary monitor")
        .monitor
        .work;
    let area = Rect {
        x: work.x + 20,
        y: work.y + work.height - size - 20,
        width: size,
        height: size,
    };
    let square = |x: i32, y: i32, width: i32, colour| -> Patch {
        let area = Rect {
            x,
            y,
            width,
            height: width,
        };
        (area, colour)
    };
    let mut patches = vec![square(0, 0, size, (255, 255, 255))];
    for (at, colour) in (0..).zip(colours) {
        if colour == qrcode::Color::Dark {
            let (column, row) = (at % side + 4, at / side + 4);
            patches.push(square(column * MODULE, row * MODULE, MODULE, (0, 0, 0)));
        }
    }
    (Canvas::open(area, &patches).expect("test window"), area)
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e09_qr_code() {
    let Some(desk) = Desk::acquire("SC-E09") else {
        return;
    };
    let (canvas, area) = code_window();
    let app = launch("SC-E09");
    let target = Target::from_window(canvas.id()).expect("test window");

    wait_until("the test window in front", || target.activate());
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    chord(&desk.session, &target, CHORD, CAPTURE_KEY).expect("hotkey");
    wait_overlay(&app);
    let inside = |x: i32, y: i32| Point {
        x: area.x + x,
        y: area.y + y,
    };
    drag(
        &desk,
        &app,
        inside(1, 1),
        inside(area.width - 1, area.height - 1),
    );
    chrome_with(&app, "cap-copy");
    key(&desk, &app, Modifiers::NONE, KEY_T);
    wait_gone(&app);

    let panel = chrome_with(&app, "cap-qr-text");
    assert_eq!(panel.element("cap-qr-text").name(), ADDRESS);
    assert!(panel.try_element("cap-qr-open").is_some());
    // nothing opened: the panel keeps the keyboard
    wait_until("the panel in front", || {
        Target::foreground().is_some_and(|front| front.pid() == app.pid())
    });
    panel.press(&desk, Modifiers::NONE, VK_ESCAPE);
    gone(&app, "cap-qr-text");
    assert_log_private(&app);
    assert_no_modifier();
}
