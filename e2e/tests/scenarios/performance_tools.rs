//! PT-01 (Connections), PT-02 (File users), PT-03 (`Not responding`), PT-04 (Find window) and
//! PT-05 (hold Ctrl). No screenshots: the views show the user's processes.

use std::ffi::OsStr;
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use e2e::{App, Desk, Window, wait_for, wait_until, windows_of};
use tt_win::input::{Modifiers, held_modifiers};
use tt_win::test_support::{DesktopSession, HeldKeys, move_mouse};
use tt_win::window_at::{Picked, window_at};
use tt_win::window_style::Point;
use winsafe::{HwKbMouse, MOUSEINPUT, SendInput, co};

use crate::common::{CHORD, VK_ENTER};
use crate::compare_format_support::answer_dialog;
use crate::performance_support::*;

const KEY_1: u16 = 0x31;
const KEY_4: u16 = 0x34;
const KEY_O: u16 = 0x4F;
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};

/// The app with its window open from the hotkey; `None` after a skip.
fn open(scenario: &'static str, desk: &Desk) -> Option<(App, Window)> {
    if e2e::hold_hotkey(CHORD, OPEN).is_none() {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return None;
    }
    let app = App::launch(scenario, &settings()).without_screenshots();
    let page = app.open_settings();
    page.activate(desk);
    press_hotkey(desk, &page);
    let window = wait_open(&app);
    Some((app, window))
}

fn selected(window: &Window, id: &str) -> bool {
    window.try_element(id).and_then(|row| row.selected()) == Some(true)
}

#[test]
#[ignore = "uses the real desktop"]
fn pt01_listening_port() {
    let Some(desk) = Desk::acquire("PT-01") else {
        return;
    };
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
    let port = listener
        .local_addr()
        .expect("its address")
        .port()
        .to_string();
    let Some((_app, window)) = open("PT-01", &desk) else {
        return;
    };
    window.press(&desk, CTRL, KEY_4);
    filter_connections(&desk, &window, &port);
    let own = format!("PID {}", std::process::id());
    wait_until("the listener of this test", || {
        let row = window.try_element("conn-row-0");
        row.is_some_and(|row| row.name().contains(&own))
    });
    window.click(&desk, "conn-row-0");
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    let id = format!("proc-row-{}", std::process::id());
    wait_until("this test selected on Processes", || selected(&window, &id));
}

fn filter_connections(desk: &Desk, window: &Window, text: &str) {
    crate::converter_support::retype(desk, window, "conn-search", text);
}

#[test]
#[ignore = "uses the real desktop"]
fn pt02_file_users() {
    let Some(desk) = Desk::acquire("PT-02") else {
        return;
    };
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("held.txt");
    std::fs::write(&path, "held").expect("a file");
    let Some((app, window)) = open("PT-02", &desk) else {
        return;
    };
    let fakes = Fakes::new();
    let fake = fakes.start_with("h", 0, &[OsStr::new("--hold"), path.as_os_str()]);
    window.press(&desk, CTRL, KEY_O);
    answer_dialog(&desk, &app, &path);
    wait_until("the holder", || {
        window.shows(&format!("PID {}", fake.identity.pid))
    });
    // only the fake opens this file, so the one holder has to be it
    let label = format!("End task {}", fake.name);
    assert!(
        window.has_item(&label),
        "the holder is not named as the fake"
    );
    let end = window.item(&label);
    window.click_element(&desk, &end, "End task in File users");
    wait_until("the question", || {
        window.try_element("dlg-confirm").is_some()
    });
    check_dialog(&desk, &window, &fake.name, &[fake.identity]);
    fake.assert_young();
    window.click(&desk, "dlg-confirm");
    wait_until("the fake to end", || !alive(fake.identity));
}

#[test]
#[ignore = "uses the real desktop"]
fn pt03_not_responding() {
    let Some(desk) = Desk::acquire("PT-03") else {
        return;
    };
    let Some((_app, window)) = open("PT-03", &desk) else {
        return;
    };
    let fakes = Fakes::new();
    let extra = ["--window", "--hang", "30"].map(OsStr::new);
    let fake = fakes.start_with("w", 0, &extra);
    filter(&desk, &window, &fakes.prefix);
    wait_row(&window, fake.identity);
    let marked = || {
        let row = window.try_element(&row(fake.identity));
        row.is_some_and(|row| row.name().contains("Not responding"))
    };
    wait_until("the row to say Not responding", marked);
    let start = Instant::now();
    while marked() {
        assert!(start.elapsed() < Duration::from_secs(40), "the mark stays");
        thread::sleep(Duration::from_millis(200));
    }
    assert!(alive(fake.identity));
}

/// The left button of the mouse, held; let go on drop, also while unwinding.
struct HeldButton;

impl HeldButton {
    fn press(session: &DesktopSession) -> Self {
        session.check_user_idle().expect("nobody at the computer");
        let held = Self;
        button(co::MOUSEEVENTF::LEFTDOWN);
        held
    }
}

impl Drop for HeldButton {
    fn drop(&mut self) {
        button(co::MOUSEEVENTF::LEFTUP);
    }
}

fn button(flags: co::MOUSEEVENTF) {
    let input = MOUSEINPUT {
        dwFlags: flags,
        ..Default::default()
    };
    // no panic: this also runs while unwinding
    let _ = SendInput(&[HwKbMouse::Mouse(input)]);
}

/// A point where a window of `pid` is on top.
fn point_on(pid: u32) -> Option<Point> {
    let points = (110..420)
        .step_by(20)
        .flat_map(|x| (110..300).step_by(20).map(move |y| (x, y)));
    points
        .into_iter()
        .find(|&(x, y)| matches!(window_at(x, y), Picked::Window { pid: of, .. } if of == pid))
        .map(|(x, y)| Point { x, y })
}

#[test]
#[ignore = "uses the real desktop"]
fn pt04_find_window() {
    let Some(desk) = Desk::acquire("PT-04") else {
        return;
    };
    let Some((_app, window)) = open("PT-04", &desk) else {
        return;
    };
    let fakes = Fakes::new();
    let fake = fakes.start_with("f", 0, &[OsStr::new("--window")]);
    wait_for("the window of the fake", || {
        windows_of(fake.identity.pid).into_iter().next()
    });
    window.activate(&desk);
    let Some(to) = point_on(fake.identity.pid) else {
        desk.skip("the window of the fake is covered");
        return;
    };
    let button_at = window.element("proc-find-window").bounds().expect("shown");
    let (left, top, width, height) = button_at;
    let from = Point {
        x: left + width / 2,
        y: top + height / 2,
    };
    move_mouse(&desk.session, from).expect("to the button");
    {
        let _held = HeldButton::press(&desk.session);
        thread::sleep(Duration::from_millis(100));
        move_mouse(&desk.session, to).expect("over the fake");
        thread::sleep(Duration::from_millis(100));
    }
    let id = row(fake.identity);
    wait_until("the fake selected", || selected(&window, &id));
}

#[test]
#[ignore = "uses the real desktop"]
fn pt05_hold_ctrl() {
    let Some(desk) = Desk::acquire("PT-05") else {
        return;
    };
    let Some((_app, window)) = open("PT-05", &desk) else {
        return;
    };
    window.press(&desk, CTRL, KEY_1);
    // the status line holds the total CPU and memory, which move
    let totals = || window.element("proc-status").name();
    wait_until("totals", || !totals().is_empty());
    window.activate(&desk);
    {
        let _held = HeldKeys::press(&desk.session, &window.target(), CTRL).expect("Ctrl held");
        wait_until("Frozen", || window.try_element("perf-frozen").is_some());
        let shown = totals();
        // several samples at the normal speed
        thread::sleep(Duration::from_secs(4));
        assert_eq!(totals(), shown, "a frozen view changed");
    }
    wait_until("the freeze to end", || {
        window.try_element("perf-frozen").is_none()
    });
    let shown = totals();
    wait_until("the totals to move again", || totals() != shown);
    assert!(!held_modifiers().any(), "a modifier is left down");
}
