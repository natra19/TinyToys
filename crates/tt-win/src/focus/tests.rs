use super::*;
use crate::system_window::SystemWindow;

#[test]
fn a_window_of_this_process_is_a_valid_target_that_is_not_above_us() {
    let window = SystemWindow::new("tt-test-focus", |_| {}).expect("window");
    let target = Target::from_window(window.id()).expect("target");
    assert_eq!(target.pid(), std::process::id());
    assert!(target.is_valid() && !target.is_above_us() && !target.is_console());
    drop(window);
    assert!(!target.is_valid());
}

#[test]
fn knows_the_console_classes() {
    assert!(is_console_class("ConsoleWindowClass"));
    assert!(is_console_class("CASCADIA_HOSTING_WINDOW_CLASS"));
    assert!(!is_console_class("Notepad"));
}

#[test]
fn a_program_that_does_not_handle_messages_does_not_answer() {
    use std::sync::mpsc;

    let (made, window) = mpsc::channel();
    let (done, finish) = mpsc::channel::<()>();
    // A hidden window whose thread waits instead of handling messages.
    let stuck = std::thread::spawn(move || {
        let window = SystemWindow::new("tt-test-stuck", |_| {}).expect("window");
        made.send(window.id()).expect("receiver");
        let _ = finish.recv();
    });
    let id = window.recv().expect("window");
    let start = Instant::now();
    assert!(!answers(hwnd(id)));
    assert!(start.elapsed() < Duration::from_secs(2));
    done.send(()).expect("thread");
    stuck.join().expect("thread");

    let own = SystemWindow::new("tt-test-answers", |_| {}).expect("window");
    assert!(answers(hwnd(own.id())));
}

#[cfg(feature = "test-support")]
#[test]
#[ignore = "uses the real desktop"]
fn activate_restores_a_minimized_window_of_this_thread_and_of_another() {
    use crate::test_support::{DesktopSession, OwnWindow, move_mouse, pump_until};
    use crate::window_style::cursor_position;
    use crate::windows_list::test_windows::{WindowGroup, is_minimized, minimize};

    let session = match DesktopSession::acquire() {
        Ok(session) => session,
        Err(error) => return crate::test_support::skip(&error.to_string()),
    };
    let restored = |target: &Target| {
        minimize(target.id());
        assert!(pump_until(Duration::from_secs(3), || is_minimized(
            target.id()
        )));
        // a move to where the pointer already is makes this the last input process
        let here = cursor_position().expect("pointer");
        move_mouse(&session, here).expect("nobody there");
        assert!(target.activate(), "not reported in front");
        assert!(target.is_foreground() && !is_minimized(target.id()));
    };

    let own = OwnWindow::open().expect("window");
    assert!(own.focus(), "test window not in front");
    restored(&own.target().expect("target"));

    let group =
        WindowGroup::open("tt-focus main", "tt-focus dialog", "tt-focus tool").expect("windows");
    let other = Target::from_window(group.main).expect("target");
    move_mouse(&session, cursor_position().expect("pointer")).expect("nobody there");
    assert!(other.activate(), "test window not in front");
    restored(&other);
}
