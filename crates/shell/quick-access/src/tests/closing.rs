//! Closing: the hotkey, focus loss, and results that come too late.

use std::time::Instant;

use super::fake::{Setup, settle};
use super::fixtures::LOOSE;
use crate::desktop::Signal;

#[test]
fn the_hotkey_closes_and_gives_the_focus_back() {
    let setup = Setup::open(Some(LOOSE));
    setup.popup.toggle(Instant::now());
    assert!(!setup.popup.is_open());
    assert_eq!(setup.lines(), ["restore"]);
}

#[test]
fn focus_loss_closes_and_leaves_the_focus_alone() {
    let setup = Setup::open(Some(LOOSE));
    setup.signal(Signal::FocusLost);
    assert!(!setup.popup.is_open());
    assert!(setup.lines().is_empty());
}

#[test]
fn a_popup_that_cannot_take_the_keyboard_closes_with_a_notice() {
    let setup = Setup::open(Some(LOOSE));
    setup.signal(Signal::NoFocus);
    assert!(!setup.popup.is_open());
    assert_eq!(setup.lines(), ["notice Couldn't open Quick Access."]);
}

#[test]
fn closed_before_the_layout_is_read_nothing_happens_later() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    setup.popup.toggle(Instant::now());
    setup.popup.toggle(Instant::now());
    settle(&setup.desktop);
    assert!(!setup.popup.is_open());
    assert!(setup.desktop.signal.borrow().is_none(), "never shown");
    assert!(setup.desktop.shell.0.lock().expect("fake").asked.is_empty());
}
