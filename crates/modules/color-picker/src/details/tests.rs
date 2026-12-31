//! The window style, on a hidden window of this test.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tt_win::system_window::SystemWindow;
use tt_win::test_support::pump_until;
use uiautomation::UIAutomation;
use uiautomation::patterns::UIWindowPattern;
use uiautomation::types::Handle;

use super::*;

/// Asked from another thread, while this one answers for its window.
fn is_topmost(window: isize) -> bool {
    let (send, answer) = mpsc::channel();
    let asking = thread::spawn(move || {
        let topmost = UIAutomation::new()
            .and_then(|automation| automation.element_from_handle(Handle::from(window)))
            .and_then(|element| element.get_pattern::<UIWindowPattern>())
            .and_then(|pattern| pattern.is_topmost());
        let _ = send.send(topmost);
    });
    let mut topmost = None;
    pump_until(Duration::from_secs(10), || {
        topmost = answer.try_recv().ok();
        topmost.is_some()
    });
    asking.join().expect("asked");
    topmost.expect("an answer").expect("a window pattern")
}

#[test]
fn color_details_stay_above_other_windows() {
    let window = SystemWindow::new("tt-test-details", |_| {}).expect("window");
    assert!(!is_topmost(window.id()));
    style(window.id());
    assert!(is_topmost(window.id()));
}
