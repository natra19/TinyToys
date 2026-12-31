//! OV-01 to OV-04: the overlay over windows of our own. Keys go to them or to the app's
//! settings window, and the one click is sent only after the test window is found under
//! the pointer.

use e2e::{App, Desk, Window, hold_hotkey, wait_for, wait_until, windows_of};
use tt_win::input::{Modifiers, wait_modifiers_released};
use tt_win::monitors::displays;
use tt_win::test_support::{chord, click, window_styles};
use tt_win::window_style::{Point, Rect, window_rect};

use crate::advanced_copy::front;
use crate::always_on_top::{Target, place};
use crate::common::{CHORD, SETTINGS, VK_TAB, f_key, go_to, wait_saved};

const TOGGLE: u16 = f_key(10);
const VK_SPACE: u16 = 0x20;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const TITLE: &str = "TinyToys overlay";
/// Physical pixels between the overlay and the edges of its monitor.
const MARGIN: i32 = 12;

/// [`SETTINGS`] with the test hotkey of the overlay and `extra` in its table.
pub(crate) fn settings(extra: &str) -> String {
    SETTINGS.replace(
        "[performance.overlay]\ntoggle_hotkey = \"\"",
        &format!("[performance.overlay]\ntoggle_hotkey = \"Ctrl+Alt+Shift+F10\"\n{extra}"),
    )
}

/// The app's shown overlay window.
fn overlay(app: &App) -> Option<isize> {
    let mut found = None;
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == app.pid()
            && window.IsWindowVisible()
            && window.GetWindowText().is_ok_and(|title| title == TITLE)
        {
            found = Some(window.ptr() as isize);
        }
        found.is_none()
    });
    found
}

/// Waits until it is there and has the styles of an overlay.
#[track_caller]
pub(crate) fn wait_overlay(app: &App) -> isize {
    wait_for("the overlay", || {
        overlay(app).filter(|&window| window_styles(window).transparent)
    })
}

#[track_caller]
fn wait_gone(app: &App) {
    wait_until("the overlay to go", || overlay(app).is_none());
}

/// What the overlay says to a screen reader.
fn text(app: &App) -> Option<String> {
    let handle = overlay(app)?;
    let window = windows_of(app.pid())
        .into_iter()
        .find(|window| window.handle() == handle)?;
    Some(window.try_element("overlay")?.name())
}

fn rect(window: isize) -> Rect {
    window_rect(window).expect("window rectangle")
}

/// The monitor that holds the top left corner of `at`.
#[track_caller]
fn monitor_of(at: Rect) -> Rect {
    displays()
        .expect("monitors")
        .into_iter()
        .map(|display| display.monitor.bounds)
        .find(|b| (b.x..b.x + b.width).contains(&at.x) && (b.y..b.y + b.height).contains(&at.y))
        .expect("a monitor under the window")
}

/// The hotkey with this test window in front.
#[track_caller]
pub(crate) fn toggle(desk: &Desk, target: &Target) {
    front(&target.window);
    wait_modifiers_released(e2e::TIMEOUT).expect("modifiers");
    let window = target.window.target().expect("target");
    assert!(window.is_foreground(), "the test window is not in front");
    chord(&desk.session, &window, CHORD, TOGGLE).expect("hotkey");
}

/// Tab until the element has the keyboard; the page scrolls with it.
#[track_caller]
pub(crate) fn tab_to(desk: &Desk, window: &Window, id: &str) {
    window.activate(desk);
    for _ in 0..80 {
        let before = window.focused_id();
        if before == id {
            return;
        }
        window.press(desk, Modifiers::NONE, VK_TAB);
        wait_until("the focus to move", || window.focused_id() != before);
    }
    panic!("Tab does not reach {id}");
}

#[track_caller]
fn press_on(desk: &Desk, window: &Window, id: &str, key: u16) {
    tab_to(desk, window, id);
    window.press(desk, Modifiers::NONE, key);
}

#[track_caller]
fn wait_option(app: &App, key: &str, expected: &str) {
    wait_until(&format!("{key} to be saved as {expected}"), || {
        let table = app.settings();
        let overlay = table.get("performance").and_then(|t| t.get("overlay"));
        let value = overlay.and_then(|t| t.get(key));
        value.is_some_and(|value| value.to_string().contains(expected))
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ov01_click_through() {
    let Some(desk) = Desk::acquire("OV-01") else {
        return;
    };
    // under the overlay's corner of the primary monitor, and one elsewhere
    let below = Target::open((0, 0));
    let other = Target::open((700, 420));
    let app = App::launch("OV-01", &settings(""));
    toggle(&desk, &below);
    let shown = wait_overlay(&app);
    let styles = window_styles(shown);
    assert!(styles.no_activate && styles.tool && styles.topmost && !styles.app);
    assert!(
        below.window.target().expect("target").is_foreground(),
        "showing the overlay took the focus"
    );

    let over = rect(shown);
    let at = Point {
        x: over.x + over.width / 2,
        y: over.y + over.height / 2,
    };
    let under = rect(below.handle);
    assert!(
        (under.x..under.x + under.width).contains(&at.x)
            && (under.y..under.y + under.height).contains(&at.y),
        "the overlay is not over the test window"
    );
    front(&other.window);
    let target = below.window.target().expect("target");
    // sends nothing unless the window under that point is the test window
    click(&desk.session, &target, at).expect("a click through the overlay");
    wait_until("the click to reach the test window", || {
        target.is_foreground()
    });
    assert!(overlay(&app).is_some());
}

#[test]
#[ignore = "uses the real desktop"]
fn ov02_options() {
    let Some(desk) = Desk::acquire("OV-02") else {
        return;
    };
    let mut app = App::launch("OV-02", &settings(""));
    let page = app.open_settings();
    page.activate(&desk);
    go_to(&desk, &page, "nav-performance", "open-performance");
    press_on(&desk, &page, "set-perf-overlay-show", VK_SPACE);
    let first = rect(wait_overlay(&app));
    let monitor = monitor_of(first);
    assert_eq!((first.x, first.y), (monitor.x + MARGIN, monitor.y + MARGIN));
    wait_until("RAM in the overlay", || {
        text(&app).is_some_and(|text| text.contains("RAM"))
    });

    press_on(&desk, &page, "set-perf-overlay-layout", VK_RIGHT);
    wait_option(&app, "layout", "expanded");
    wait_until("a column", || {
        overlay(&app).is_some_and(|w| rect(w).height > first.height)
    });
    for corner in ["top-right", "bottom-left", "bottom-right"] {
        press_on(&desk, &page, "set-perf-overlay-corner", VK_DOWN);
        wait_option(&app, "corner", corner);
    }
    let bottom_right = |window: isize| {
        let at = rect(window);
        (at.x + at.width, at.y + at.height)
            == (
                monitor.x + monitor.width - MARGIN,
                monitor.y + monitor.height - MARGIN,
            )
    };
    wait_until("the bottom right corner", || {
        overlay(&app).is_some_and(bottom_right)
    });
    let medium = rect(wait_overlay(&app));
    press_on(&desk, &page, "set-perf-overlay-size", VK_RIGHT);
    wait_option(&app, "size", "large");
    wait_until("a larger overlay, still in its corner", || {
        overlay(&app).is_some_and(|w| rect(w).height > medium.height && bottom_right(w))
    });
    press_on(&desk, &page, "set-perf-overlay-metric-ram", VK_SPACE);
    wait_until("RAM to leave the overlay", || {
        text(&app).is_some_and(|text| text.contains("CPU") && !text.contains("RAM"))
    });
    let large = rect(wait_overlay(&app));

    app.restart();
    assert!(overlay(&app).is_none(), "shown right after a start");
    let page = app.open_settings();
    page.activate(&desk);
    page.press(&desk, CHORD, TOGGLE);
    wait_until("the same place and size again", || {
        overlay(&app).is_some_and(|w| bottom_right(w) && rect(w).height == large.height)
    });
    wait_until("the same metrics again", || {
        text(&app).is_some_and(|text| text.contains("CPU") && !text.contains("RAM"))
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn ov03_full_screen_only() {
    let Some(desk) = Desk::acquire("OV-03") else {
        return;
    };
    let target = Target::open((100, 100));
    let app = App::launch("OV-03", &settings("show = \"fullscreen\""));
    toggle(&desk, &target);
    let small = rect(target.handle);
    let monitor = monitor_of(small);
    // past the edges, so that the frame without its invisible borders still covers them
    let by = (9 * tt_win::pins::probe::dpi(target.handle) as i32) / 96;
    for _ in 0..2 {
        place(
            target.handle,
            monitor.x - by,
            monitor.y - by,
            monitor.width + 2 * by,
            monitor.height + 2 * by,
        );
        wait_overlay(&app);
        place(target.handle, small.x, small.y, small.width, small.height);
        wait_gone(&app);
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn ov04_toggle() {
    let Some(desk) = Desk::acquire("OV-04") else {
        return;
    };
    let is_free = || hold_hotkey(CHORD, TOGGLE).is_some();
    if !is_free() {
        desk.skip("another program owns Ctrl+Alt+Shift+F10");
        return;
    }
    let target = Target::open((200, 200));
    let app = App::launch("OV-04", &settings(""));
    toggle(&desk, &target);
    wait_overlay(&app);
    toggle(&desk, &target);
    wait_gone(&app);
    toggle(&desk, &target);
    wait_overlay(&app);

    let page = app.open_settings();
    page.activate(&desk);
    go_to(&desk, &page, "nav-performance", "open-performance");
    page.click(&desk, "switch-performance");
    wait_saved(&app, "performance", "enabled", "false");
    wait_gone(&app);
    wait_until("the hotkey to be released", is_free);
}
