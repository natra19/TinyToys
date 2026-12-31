//! FP-02: no trace session or PresentMon process is left after a kill plus restart, or after
//! quit. It needs a PC whose account already has the access; it never changes it.

use std::process::{Command, Stdio};

use e2e::{App, Desk, tray_menu, wait_until};
use tt_win::process::Snapshot;

use crate::always_on_top::Target;
use crate::performance_overlay::{settings, toggle, wait_overlay};

const SESSION: &str = "TinyToys-FPS";
const PRESENTMON: &str = "PresentMon-2.6.1-x64.exe";

/// The PresentMon processes the app started.
fn captures(app: u32) -> usize {
    Snapshot::default()
        .take()
        .expect("process list")
        .iter()
        .filter(|process| process.parent_pid == app)
        .filter(|process| process.name.eq_ignore_ascii_case(PRESENTMON))
        .count()
}

/// Asks Windows, which only reads. There is at most one session of a name.
fn session_exists() -> bool {
    let windows = tt_win::process::windows_directory().expect("Windows folder");
    Command::new(windows.join("System32").join("logman.exe"))
        .args(["query", SESSION, "-ets"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("logman")
        .success()
}

#[track_caller]
fn wait_capturing(app: &App) {
    wait_until("one capture and its session", || {
        captures(app.pid()) == 1 && session_exists()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn fp02_no_orphaned_sessions() {
    let Some(desk) = Desk::acquire("FP-02") else {
        return;
    };
    if !tt_win::fps_access::read().is_ok_and(|membership| membership.in_token) {
        desk.skip("this account has no access to event tracing");
        return;
    }
    if session_exists() {
        desk.skip("a TinyToys-FPS session already runs, perhaps the user's own app");
        return;
    }
    let target = Target::open((200, 200));
    let mut app = App::launch("FP-02", &settings("metrics = [\"fps\"]"));
    toggle(&desk, &target);
    wait_overlay(&app);
    wait_capturing(&app);

    let killed = app.pid();
    app.kill();
    wait_until("the job to end PresentMon", || captures(killed) == 0);

    app.start_again();
    toggle(&desk, &target);
    wait_overlay(&app);
    wait_capturing(&app);

    let pid = app.pid();
    let Some(menu) = tray_menu(pid) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    wait_until("no capture and no session", || {
        captures(pid) == 0 && !session_exists()
    });
}
