//! S3: the popup takes the keyboard from a global hotkey and the previous window gets it back.

use std::thread;
use std::time::Duration;

use tt_win::input::held_modifiers;
use tt_win::test_support::{skip, type_text};

use crate::popup::{CloseReason, PopupEvent, PreviewTarget};
use crate::ui_thread::{Desk, VK_ENTER, VK_ESCAPE, drop_popup, on_ui};

const ROUNDS: usize = 20;
const SETTLE: Duration = Duration::from_millis(100);

/// Type, Enter, Esc twice (clear the filter, close); then the previous window returns.
fn round(desk: &Desk) -> Result<(), String> {
    let popup = desk.open("current", false)?;
    // sent once the popup has the keyboard
    desk.expect(|e| *e == PopupEvent::HistoryOpened)?;
    thread::sleep(SETTLE);
    type_text(&desk.session, &popup, "cargo")?;
    thread::sleep(SETTLE);
    desk.press(&popup, VK_ENTER)?;
    desk.expect(
        |e| matches!(e, PopupEvent::Paste(PreviewTarget::Item { id, format: None }) if id == "4"),
    )?;
    desk.press(&popup, VK_ESCAPE)?;
    thread::sleep(SETTLE);
    desk.press(&popup, VK_ESCAPE)?;
    desk.expect(|e| *e == PopupEvent::Closed(CloseReason::Escape))?;
    let previous = desk.previous_target();
    if !on_ui(move || previous.activate()) {
        return Err("the previous window could not be made foreground again".into());
    }
    drop_popup();
    if held_modifiers().any() {
        return Err(format!("modifiers left down: {:?}", held_modifiers()));
    }
    Ok(())
}

/// Focus loss closes the popup, which leaves the focus where the user put it.
fn focus_loss(desk: &Desk) -> Result<(), String> {
    desk.open("current", false)?;
    if !desk.previous.focus() {
        return Err("could not move the focus away".into());
    }
    desk.expect(|e| *e == PopupEvent::Closed(CloseReason::FocusLost))?;
    thread::sleep(SETTLE);
    if !desk.previous_target().is_foreground() {
        return Err("the popup took the focus back".into());
    }
    drop_popup();
    Ok(())
}

#[test]
#[ignore = "takes the keyboard and focus"]
fn s3_popup_takes_the_keyboard_and_gives_it_back() {
    let desk = match Desk::start() {
        Ok(desk) => desk,
        Err(reason) => return skip(&reason),
    };
    for number in 1..=ROUNDS {
        round(&desk).unwrap_or_else(|why| panic!("round {number}: {why}"));
    }
    focus_loss(&desk).expect("focus loss");
    desk.session
        .check_user_idle()
        .expect("nobody touched the machine");
}
