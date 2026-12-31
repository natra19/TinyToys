//! The paste popup with made-up content.
//!
//! `cargo run -p advanced-copy --example popup -- <state> [dark]`, where `<state>` is one of
//! `demo::STATES`. Press Tab to switch views, Right and Left to expand and collapse; Esc ends.

#[allow(dead_code)]
#[path = "../src/popup.rs"]
mod popup;

#[allow(dead_code)]
#[path = "../tests/popup_desktop/demo.rs"]
mod demo;

use popup::PopupEvent;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let wanted = arguments.next().unwrap_or_else(|| "current".into());
    let dark = arguments.next().is_some_and(|a| a == "dark");
    let state = demo::STATES
        .into_iter()
        .find(|state| *state == wanted)
        .ok_or_else(|| format!("unknown state; one of {:?}", demo::STATES))?;
    let slot = demo::Shared::default();
    demo::open(&slot, state, dark, |event| {
        println!("{event:?}");
        if let PopupEvent::Closed(_) = event
            && let Err(error) = slint::quit_event_loop()
        {
            eprintln!("{error}");
        }
    })?;
    slint::run_event_loop_until_quit()?;
    Ok(())
}
