//! CP-01b: whole picks while another program holds the clipboard, so that the app can never
//! write and nothing reaches the clipboard or its history.

use std::time::Duration;

use e2e::{App, Desk, Window, wait_for, wait_until};
use tt_win::clipboard;
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::screen_pick::probe::is_above;
use tt_win::test_support::{ClipboardHolder, EditKind, TestWindow, WindowOptions, chord, click};
use tt_win::window_style::{Rect, move_window, window_rect};

use crate::color_picker_support::*;
use crate::common::{CHORD, SETTINGS, VK_ENTER, VK_ESCAPE};
use crate::history::history_enabled;

const BUSY: &str = "Clipboard is busy. Try again.";
/// Far longer than the scenario: the holder is ended by the test, never by itself.
const HOLD: Duration = Duration::from_secs(600);

fn history_ids() -> Option<Vec<String>> {
    history_enabled()
        .then(|| tt_win::clipboard_history::ids(Duration::from_secs(5)).ok())
        .flatten()
}

/// The clipboard cannot be opened. What it holds is dropped unread.
fn held() -> bool {
    clipboard::read(Duration::from_millis(300)).is_err()
}

/// The app gave up writing while the clipboard was still held, and the screen is free.
#[track_caller]
fn gave_up(app: &App) {
    wait_said(app, BUSY);
    assert!(held(), "the holder had let the clipboard go");
    wait_gone(app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn cp01_pick_with_a_busy_clipboard() {
    let Some(desk) = Desk::acquire("CP-01b") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let history = history_ids();
    let app = App::launch("CP-01b", SETTINGS);
    let scene = Scene::open();
    let other = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let sequence = clipboard::sequence_number();
    let holder = wait_for("a helper to hold the clipboard", || {
        ClipboardHolder::hold(HOLD).ok()
    });
    assert!(held(), "the clipboard is not held");

    by_click(&desk, &app, &scene);
    by_enter_in_rgb(&desk, &app, &scene);
    by_button_with_details(&desk, &app, &scene, &other);
    pick_over_the_details_window(&desk, &app, &scene);

    assert!(held(), "the holder had let the clipboard go");
    assert_eq!(clipboard::sequence_number(), sequence);
    drop(holder);
    wait_until("the clipboard free again", || !held());
    assert_eq!(clipboard::sequence_number(), sequence);
    let after = history_ids();
    println!(
        "CP-01b: history holds {:?} before, {:?} after",
        history.as_ref().map(Vec::len),
        after.as_ref().map(Vec::len)
    );
    assert!(after == history, "the history changed");
    assert_no_codes(&app);
}

fn by_click(desk: &Desk, app: &App, scene: &Scene) {
    scene.pick(desk, app);
    aim(desk, app, scene, (50, 100), A);
    let before = scene.canvas.received();
    let overlay = in_front(app);
    click(&desk.session, &overlay, scene.at(50, 100)).expect("click");
    gave_up(app);
    scene.wait_front();
    assert_eq!(
        scene.canvas.received(),
        before,
        "the click reached the window"
    );
    wait_stored(app, &[A]);
}

fn by_enter_in_rgb(desk: &Desk, app: &App, scene: &Scene) {
    wait_no_notice(app);
    choose(desk, app, &[("format-rgb", "format", "rgb")]);
    scene.pick(desk, app);
    aim(desk, app, scene, (205, 100), "rgb(193, 87, 46)");
    let before = scene.canvas.received();
    key(desk, app, Modifiers::NONE, VK_ENTER);
    gave_up(app);
    scene.wait_front();
    assert_eq!(scene.canvas.received(), before, "Enter reached the window");
    wait_stored(app, &[B, A]);
}

#[track_caller]
fn shown_details(app: &App, lines: [&str; 4]) -> Window {
    let details = wait_for("the Color details window", || details_window(app));
    for line in lines {
        wait_until(&format!("the window to show {line}"), || {
            details.shows(line)
        });
    }
    wait_until("the details window in front", || {
        details.target().is_foreground()
    });
    details
}

/// Started with the page's button; a colour already in the list is picked again.
fn by_button_with_details(desk: &Desk, app: &App, scene: &Scene, other: &TestWindow) {
    wait_no_notice(app);
    choose(
        desk,
        app,
        &[("after-pick-details", "after_pick", "details")],
    );
    let window = page(desk, app);
    window.click(desk, "pick-color");
    wait_picking(app);
    aim(desk, app, scene, (50, 100), "rgb(59, 122, 25)");
    let before = scene.canvas.received();
    let overlay = in_front(app);
    click(&desk.session, &overlay, scene.at(50, 100)).expect("click");
    gave_up(app);
    let details = shown_details(
        app,
        [
            "HEX #3B7A19",
            "RGB rgb(59, 122, 25)",
            "HSL hsl(99, 66%, 29%)",
            "OKLCH oklch(51.8% 0.143 137.2)",
        ],
    );
    assert_eq!(
        scene.canvas.received(),
        before,
        "the click reached the window"
    );
    wait_stored(app, &[A, B]);

    assert!(other.focus(), "the other window did not come to the front");
    let chosen = other.target().expect("test window");
    assert!(
        is_above(details.handle(), chosen.id()),
        "the details window went under another window"
    );
    details.activate(desk);
    chord(&desk.session, &details.target(), Modifiers::NONE, VK_ESCAPE).expect("Esc");
    wait_until("the details window closed", || {
        details_window(app).is_none()
    });
    wait_until("the focus back in the settings window", || {
        window.target().is_foreground()
    });
    assert_no_modifier();
    wait_recent(&window, &[A, B]);
    window.close();
    wait_until("the settings window closed", || {
        app.settings_window().is_none()
    });
}

/// The open details window is moved over the test window; a new pick closes it, and the
/// frozen picture shows what was behind it.
fn pick_over_the_details_window(desk: &Desk, app: &App, scene: &Scene) {
    scene.pick(desk, app);
    aim(desk, app, scene, (300, 100), "rgb(93, 47, 139)");
    key(desk, app, Modifiers::NONE, VK_ENTER);
    gave_up(app);
    let details = shown_details(
        app,
        [
            "HEX #5D2F8B",
            "RGB rgb(93, 47, 139)",
            "HSL hsl(270, 49%, 36%)",
            "OKLCH oklch(41.3% 0.148 303.5)",
        ],
    );
    wait_stored(app, &[C, A, B]);
    wait_no_notice(app);

    let size = window_rect(details.handle()).expect("details window");
    // its lower right corner stays on the test window, so that it stays on the monitor
    let over = Rect {
        x: scene.area.x + scene.area.width - size.width,
        y: scene.area.y + scene.area.height - size.height,
        ..size
    };
    move_window(details.handle(), over).expect("move");
    let point = scene.at(50, 100);
    wait_until("the details window over the colour", || {
        window_rect(details.handle()).is_ok_and(|r| {
            (r.x..r.x + r.width).contains(&point.x) && (r.y..r.y + r.height).contains(&point.y)
        })
    });

    details.activate(desk);
    let front: Target = details.target();
    chord(&desk.session, &front, CHORD, PICK).expect("hotkey");
    wait_picking(app);
    wait_until("the details window closed", || {
        details_window(app).is_none()
    });
    aim(desk, app, scene, (50, 100), "rgb(59, 122, 25)");
    key(desk, app, Modifiers::NONE, VK_ESCAPE);
    wait_gone(app);
    scene.wait_front();
    assert_no_modifier();
    wait_stored(app, &[C, A, B]);
}
