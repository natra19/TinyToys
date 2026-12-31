//! AOT-04 to AOT-06: refusals, everything that ends the tool, and crash recovery.

use std::time::{Duration, Instant};

use e2e::{App, Desk, EndSession, hold_hotkey, tray_menu, wait_until};
use tt_win::input::wait_modifiers_released;
use tt_win::pins::probe;
use tt_win::test_support::WindowOptions;
use tt_win::window_style::set_topmost;

use crate::advanced_copy::{let_pass, wait_notice};
use crate::always_on_top::*;
use crate::common::{CHORD, f_key};

const SWITCH: &str = "switch-always-on-top";

fn ex_style(window: isize) -> u32 {
    let mut style = 0;
    let _ = winsafe::EnumWindows(|w| {
        if w.ptr() as isize == window {
            style = w.style_ex().raw();
        }
        true
    });
    style
}

/// Presses the hotkey on a window that must be left as it is.
#[track_caller]
fn refused(desk: &Desk, app: &App, target: &Target, notice: &str) {
    let before = ex_style(target.handle);
    hotkey(desk, target);
    wait_notice(app, notice);
    let_pass(Duration::from_millis(500));
    assert_eq!(ex_style(target.handle), before, "the window was changed");
    assert!(!probe::marked(target.handle));
    assert!(borders(app).is_empty());
}

#[test]
#[ignore = "uses the real desktop"]
fn aot04_refused_windows_stay_as_they_are() {
    let Some(desk) = Desk::acquire("AOT-04") else {
        return;
    };
    let target = Target::open((200, 200));
    {
        let app = App::launch("AOT-04", &settings(&[], "light"));
        set_topmost(target.handle, true).expect("topmost");
        refused(&desk, &app, &target, "This window is already on top.");
        assert!(probe::topmost(target.handle));
        set_topmost(target.handle, false).expect("not topmost");

        // TinyToys' own window is no window to pin
        let window = app.open_settings();
        window.activate(&desk);
        let before = ex_style(window.handle());
        window.press(&desk, CHORD, f_key(TOGGLE));
        wait_notice(&app, "No window to pin.");
        assert_eq!(ex_style(window.handle()), before);
        assert!(borders(&app).is_empty());
    }
    // another letter case: names are compared without it
    let exe = test_exe();
    let app = App::launch("AOT-04", &settings(&[exe.to_uppercase()], "light"));
    refused(&desk, &app, &target, &format!("{exe} is excluded."));
}

#[track_caller]
fn pin_both(desk: &Desk, app: &App, first: &Target, second: &Target) {
    pin(desk, app, first);
    pin(desk, app, second);
    assert_eq!(borders(app).len(), 2);
}

#[track_caller]
fn assert_free(targets: &[&Target]) {
    wait_until("no window left on top", || {
        targets.iter().all(|t| t.is_free())
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn aot05_disable_quit_and_session_end_unpin_everything() {
    let Some(desk) = Desk::acquire("AOT-05") else {
        return;
    };
    let first = Target::open((150, 150));
    let second = Target::open((850, 150));
    let mut app = App::launch("AOT-05", &settings(&[], "light"));
    let window = app.open_settings();
    pin_both(&desk, &app, &first, &second);

    window.element(SWITCH).toggle();
    wait_free(&app, &[&first, &second]);
    wait_until("the hotkey to be free", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_some()
    });
    window.element(SWITCH).toggle();
    wait_until("the hotkey again", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_none()
    });

    pin_both(&desk, &app, &first, &second);
    wait_modifiers_released(e2e::TIMEOUT).expect("modifiers");
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    assert_free(&[&first, &second]);

    app.start_again();
    pin_both(&desk, &app, &first, &second);
    let mut session = EndSession::prepare(&app);
    session.send();
    app.wait_ended();
    assert_free(&[&first, &second]);
}

#[test]
#[ignore = "uses the real desktop"]
fn aot05b_a_hung_pinned_window_blocks_nothing() {
    let Some(desk) = Desk::acquire("AOT-05b") else {
        return;
    };
    let hang = Duration::from_secs(30);
    let options = WindowOptions {
        slow_paste: hang,
        ..WindowOptions::default()
    };
    let hung = Target::with((150, 150), options);
    let other = Target::open((850, 150));
    let mut app = App::launch("AOT-05b", &settings(&[], "light"));
    let window = app.open_settings();
    pin_both(&desk, &app, &hung, &other);

    let since = Instant::now();
    probe::hang(probe::child(hung.handle));
    // Windows calls a window hung after five seconds without a look at its messages
    let_pass(Duration::from_secs(6));
    window.element(SWITCH).toggle();
    wait_until("the borders to go and the other window to be freed", || {
        borders(&app).is_empty() && other.is_free()
    });
    wait_until("the hotkey to be free", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_some()
    });
    println!("AOT-05b: disabled after {:?}", since.elapsed());
    assert!(
        since.elapsed() < hang,
        "the tool waited for the hung window"
    );

    // quit while a pinned window hangs, from a fresh pin
    window.element(SWITCH).toggle();
    wait_until("the hotkey again", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_none()
    });
    while since.elapsed() < hang {
        let_pass(Duration::from_millis(200));
    }
    assert_free(&[&hung]);
    pin_both(&desk, &app, &hung, &other);
    // the menu is opened first: UI Automation itself stalls on a hung window while it looks
    // for one among all top-level windows
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    let quit = menu.item("Quit");
    let since = Instant::now();
    probe::hang(probe::child(hung.handle));
    let_pass(Duration::from_secs(6));
    quit.invoke();
    app.wait_ended();
    println!("AOT-05b: quit after {:?}", since.elapsed());
    assert!(
        since.elapsed() < hang,
        "quitting waited for the hung window"
    );
    assert!(other.is_free());
    // the request is queued for the hung window, which applies it on waking
    while since.elapsed() < hang {
        let_pass(Duration::from_millis(200));
    }
    assert_free(&[&hung]);
}

#[test]
#[ignore = "uses the real desktop"]
fn aot06_a_start_after_a_kill_unpins_the_leftover() {
    let Some(desk) = Desk::acquire("AOT-06") else {
        return;
    };
    let pinned = Target::open((150, 150));
    let unrelated = Target::open((850, 150));
    let mut app = App::launch("AOT-06", &settings(&[], "light"));
    pin(&desk, &app, &pinned);
    set_topmost(unrelated.handle, true).expect("topmost");

    let old = borders(&app);
    app.kill();
    assert!(old.iter().all(|&b| !probe::exists(b)), "a border is left");
    assert!(pinned.is_pinned(), "nothing should be left to unpin");

    app.start_again();
    wait_notice(&app, "Unpinned windows left over from last time.");
    wait_free(&app, &[&pinned]);
    let_pass(Duration::from_millis(500));
    assert!(
        probe::topmost(unrelated.handle),
        "a window that was never ours was changed"
    );
}
