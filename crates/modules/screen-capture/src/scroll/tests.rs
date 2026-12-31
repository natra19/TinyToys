mod geometry;
mod session;

use tt_core::capture::scroll::{End, Event, ScrollStop};
use tt_core::capture::stitch::Refusal;

use super::PanelMode;
use super::face::grouped;
use super::state::{Command, Effect, Ending, State};
use crate::flow::Key;
use crate::output::Finish;

fn progress(rows: u32, lost: bool) -> Event {
    Event::Progress {
        rows,
        max_rows: 21_000,
        lost: lost.then_some(Refusal::NoMatch),
        marks: 0,
        warnings: 0,
    }
}

fn state(rows: u32) -> State {
    let mut state = State::new(500, false);
    state.report(progress(rows, false));
    state
}

#[test]
fn says_how_to_scroll_and_how_much_there_is() {
    let face = state(2480).face();
    assert_eq!(face.mode, PanelMode::Manual);
    assert_eq!(face.title, "Scrolling capture");
    assert_eq!(face.text, "Scroll the page yourself, at a steady pace.");
    assert_eq!((face.height.as_str(), face.label), ("2,480 px", "so far"));
    assert_eq!(face.frame, Some(false));
    assert_eq!(grouped(1_000_000), "1,000,000");
}

#[test]
fn scrolling_for_the_user_and_back() {
    let mut state = state(500);
    assert_eq!(state.command(Command::Scroll), Effect::Scroll);
    state.report(Event::ScrollingStarted);
    let face = state.face();
    assert_eq!(
        (face.mode, face.title),
        (PanelMode::Auto, "Scrolling for you")
    );
    assert!(face.text.starts_with("Keep the mouse still."));

    state.report(Event::Paused(true));
    assert_eq!(state.face().text, "Paused while a key is held.");
    state.report(Event::Paused(false));

    assert_eq!(state.command(Command::Escape), Effect::StopScrolling);
    state.report(Event::ScrollingStopped(ScrollStop::Requested));
    assert_eq!(state.face().mode, PanelMode::Manual);
}

#[test]
fn a_lost_match_is_said_and_colours_the_frame() {
    let mut state = state(500);
    state.report(progress(900, true));
    let face = state.face();
    assert_eq!(face.warning, "Match lost.");
    assert_eq!(face.text, "Scroll back up a little.");
    assert_eq!(face.frame, Some(true));
    state.report(progress(900, false));
    assert_eq!(state.face().warning, "");
}

#[test]
fn every_reason_to_stop_scrolling_has_its_words() {
    for (reason, words) in [
        (ScrollStop::PointerMoved, "mouse moved"),
        (ScrollStop::FocusLost, "Another window took the keyboard"),
        (ScrollStop::Elevated, "runs as administrator"),
        (ScrollStop::Covered, "covers the page"),
        (ScrollStop::InputFailed, "did not take"),
        (ScrollStop::WheelElsewhere, "Scroll inactive windows"),
        (ScrollStop::NoMovement, "doesn\u{2019}t scroll this way"),
    ] {
        let mut state = state(500);
        state.command(Command::Scroll);
        state.report(Event::ScrollingStopped(reason));
        let face = state.face();
        assert!(face.text.contains(words), "{reason:?}: {}", face.text);
        assert_eq!(face.can_scroll, reason != ScrollStop::Elevated);
    }
}

#[test]
fn an_administrator_window_cannot_be_scrolled_from_the_start() {
    let mut state = State::new(500, true);
    assert!(!state.face().can_scroll);
    assert_eq!(state.command(Command::Scroll), Effect::None);
    assert!(state.face().text.contains("administrator"));
}

#[test]
fn done_preview_and_save_end_with_the_picture() {
    for (command, finish) in [
        (Command::Done, Finish::Copy),
        (Command::Hotkey, Finish::Copy),
        (Command::Preview, Finish::Preview),
        (Command::Save, Finish::Save),
    ] {
        let mut state = state(900);
        assert_eq!(state.command(command), Effect::Done);
        assert_eq!(state.face().mode, PanelMode::Finishing);
        assert_eq!(
            state.ended(End::Done, true),
            Ending::Output { finish, full: None }
        );
    }
}

#[test]
fn the_end_of_the_page_and_the_longest_picture_are_kept() {
    let mut state = state(900);
    assert_eq!(
        state.ended(End::EndReached, true),
        Ending::Output {
            finish: Finish::Copy,
            full: None
        }
    );
    let mut full = self::state(21_000);
    assert_eq!(
        full.ended(End::Full, true),
        Ending::Output {
            finish: Finish::Copy,
            full: Some(21_000)
        }
    );
}

#[test]
fn every_other_end_offers_the_part_with_its_reason() {
    for (end, words) in [
        (End::LostMatch, "part above the change is complete"),
        (End::TargetChanged, "part above the change is complete"),
        (End::TargetClosed, "window closed"),
        (End::DisplayChanged, "display changed"),
        (End::TimeLimit, "10 minutes"),
        (End::Locked, "PC was locked or went to sleep"),
        (End::SourceFailed, "could no longer be read"),
        (End::Failed, "could no longer be read"),
    ] {
        let mut state = state(900);
        assert_eq!(state.ended(end, true), Ending::Offer, "{end:?}");
        let face = state.face();
        assert_eq!(face.title, "Capture stopped");
        assert!(face.text.contains(words), "{end:?}: {}", face.text);
        let frame = (end != End::DisplayChanged).then_some(false);
        assert_eq!((face.label, face.frame), ("kept", frame));
    }
    assert_eq!(state(1).ended(End::SourceFailed, false), Ending::Fail);
    assert_eq!(state(1).ended(End::Cancelled, false), Ending::Close);
}

#[test]
fn a_display_change_offers_the_part_instead_of_copying_it() {
    let mut state = state(900);
    state.display_changed();
    assert_eq!(state.ended(End::Done, true), Ending::Offer);
    assert!(state.face().text.contains("display changed"));
}

#[test]
fn more_than_a_screen_is_asked_about_before_it_is_dropped() {
    let mut short = state(500);
    assert_eq!(short.command(Command::Escape), Effect::Close);

    let mut long = state(2480);
    assert_eq!(long.command(Command::Cancel), Effect::None);
    let face = long.face();
    assert_eq!(face.mode, PanelMode::Confirm);
    assert_eq!(face.text, "Discard 2,480 px?");
    assert_eq!(long.command(Command::Done), Effect::None);
    assert_eq!(long.key(Key::Enter, false), Some(Command::Keep));
    assert_eq!(long.key(Key::Escape, false), Some(Command::Keep));
    assert_eq!(long.key(Key::Char('A'), false), None);
    long.command(Command::Keep);
    assert_eq!(long.face().mode, PanelMode::Manual);
    long.command(Command::Cancel);
    assert_eq!(long.key(Key::Char('D'), false), Some(Command::Discard));
    assert_eq!(long.command(Command::Discard), Effect::Close);
}

#[test]
fn esc_stops_scrolling_first_and_then_asks() {
    let mut state = state(2480);
    state.command(Command::Scroll);
    assert_eq!(state.command(Command::Escape), Effect::StopScrolling);
    state.report(Event::ScrollingStopped(ScrollStop::Requested));
    assert_eq!(state.command(Command::Escape), Effect::None);
    assert_eq!(state.face().mode, PanelMode::Confirm);
}

#[test]
fn keys_follow_the_spec() {
    let mut state = state(900);
    let key = |state: &State, c, control| state.key(Key::Char(c), control);
    assert_eq!(key(&state, 'A', false), Some(Command::Scroll));
    assert_eq!(key(&state, 'E', false), Some(Command::Preview));
    assert_eq!(key(&state, 'S', true), Some(Command::Save));
    assert_eq!(key(&state, 'S', false), Some(Command::Again));
    assert_eq!(state.key(Key::Enter, false), Some(Command::Done));
    // nothing to start again while it runs
    assert_eq!(state.command(Command::Again), Effect::None);
    state.ended(End::LostMatch, true);
    assert_eq!(state.key(Key::Enter, false), Some(Command::Copy));
    assert_eq!(state.command(Command::Again), Effect::Again);
}
