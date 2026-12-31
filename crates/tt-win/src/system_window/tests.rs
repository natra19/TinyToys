use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

use super::*;

fn send(window: &SystemWindow, message: u32, wparam: usize) {
    // SAFETY: a window owned by this thread.
    unsafe { SendMessageW(window.handle.hwnd, message, Some(WPARAM(wparam)), None) };
}

#[test]
fn delivers_typed_events_and_survives_a_panic() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let window = SystemWindow::new("tt-test-events", move |event| {
        log.borrow_mut().push(event);
        assert!(event != SystemEvent::TimeChanged, "deliberate panic");
    })
    .expect("window");
    send(&window, WM_HOTKEY, 7);
    send(&window, WM_TIMECHANGE, 0);
    send(&window, WM_DISPLAYCHANGE, 0);
    send(&window, second_instance_message(), 0);
    assert_eq!(
        *seen.borrow(),
        [
            SystemEvent::Hotkey(7),
            SystemEvent::TimeChanged,
            SystemEvent::DisplayChanged,
            SystemEvent::SecondInstance
        ]
    );
}

#[test]
fn nested_messages_are_delivered_after_the_callback_returns() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let target = Rc::new(std::cell::Cell::new(0isize));
    let (log, inner) = (seen.clone(), target.clone());
    let window = SystemWindow::new("tt-test-nested", move |event| {
        log.borrow_mut().push((event, "enter"));
        if event == SystemEvent::Hotkey(1) {
            // SAFETY: the same window, on this thread.
            unsafe {
                SendMessageW(
                    crate::handle::hwnd(inner.get()),
                    WM_HOTKEY,
                    Some(WPARAM(2)),
                    None,
                )
            };
        }
        log.borrow_mut().push((event, "leave"));
    })
    .expect("window");
    target.set(window.id());
    send(&window, WM_HOTKEY, 1);
    let order: Vec<(SystemEvent, &str)> = seen.borrow().clone();
    assert_eq!(order[1], (SystemEvent::Hotkey(1), "leave"));
    assert_eq!(order[2], (SystemEvent::Hotkey(2), "enter"));
}

#[test]
fn closing_the_window_from_outside_keeps_it_alive() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let window = SystemWindow::new("tt-test-close", move |event| log.borrow_mut().push(event))
        .expect("window");
    send(&window, WM_CLOSE, 0);
    send(&window, WM_HOTKEY, 3);
    assert_eq!(*seen.borrow(), [SystemEvent::Hotkey(3)]);
}

#[test]
fn the_session_ends_only_when_windows_confirms_it() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let window = SystemWindow::new("tt-test-session", move |event| log.borrow_mut().push(event))
        .expect("window");
    let ask = || {
        // SAFETY: a window owned by this thread; this message ends nothing.
        unsafe { SendMessageW(window.handle.hwnd, WM_QUERYENDSESSION, None, None) }
    };
    // A shutdown that another program cancels.
    assert_eq!(ask(), LRESULT(1));
    send(&window, WM_ENDSESSION, 0);
    assert!(seen.borrow().is_empty());
    // A real one: delivered before the send returns.
    assert_eq!(ask(), LRESULT(1));
    assert!(seen.borrow().is_empty());
    send(&window, WM_ENDSESSION, 1);
    assert_eq!(*seen.borrow(), [SystemEvent::SessionEnding]);
}
