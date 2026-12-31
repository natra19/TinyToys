use std::cell::Cell;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

use super::*;
use crate::system_window::{SystemEvent, SystemWindow};

#[test]
fn a_second_instance_is_refused_and_wakes_the_first() {
    let key = format!("tt-test-{}", std::process::id());
    let first = acquire(&key).expect("acquire");
    assert!(first.is_some());
    assert!(acquire(&key).expect("acquire again").is_none());
    let woken = Rc::new(Cell::new(false));
    let flag = woken.clone();
    let _window = SystemWindow::new(&key, move |event| {
        flag.set(flag.get() || event == SystemEvent::SecondInstance);
    })
    .expect("window");
    signal_existing(&key).expect("signal");
    let mut message = MSG::default();
    // SAFETY: draining this thread's queue.
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        // SAFETY: a message just taken from the queue.
        unsafe { DispatchMessageW(&message) };
    }
    assert!(woken.get());
    drop(first);
    assert!(acquire(&key).expect("after release").is_some());
}
