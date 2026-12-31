//! What input means, without a window.

use std::time::{Duration, Instant};

use tt_core::capture::Point;

use super::super::input::{ESCAPE_GRACE, ESCAPE_TIMEOUT, FOCUS_GRACE, Front, Input, Raw, Step};
use super::super::{Button, CloseReason, Escape, Modifiers, OverlayEvent};

const ESC: u16 = 0x1B;
const ENTER: u16 = 0x0D;
const F4: u16 = 0x73;
const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
};
const AT: Point = Point { x: -40, y: 7 };

fn tap(input: &mut Input, key: u16, mods: Modifiers, escape: Escape, now: Instant) -> Option<Step> {
    input.on(Raw::KeyDown { key, repeat: false }, mods, escape, now);
    input.on(Raw::KeyUp(key), mods, escape, now)
}

const ESCAPED: Option<Step> = Some(Step::Close(CloseReason::Escape));

fn esc_reported() -> Option<Step> {
    Some(Step::Report(OverlayEvent::KeyUp {
        key: ESC,
        modifiers: NONE,
    }))
}

#[test]
fn escape_closes_on_release_when_there_is_no_step_back() {
    let (mut input, now) = (Input::default(), Instant::now());
    let down = Raw::KeyDown {
        key: ESC,
        repeat: false,
    };
    assert!(matches!(
        input.on(down, NONE, Escape::Closes, now),
        Some(Step::Report(_))
    ));
    assert_eq!(
        input.on(Raw::KeyUp(ESC), NONE, Escape::Closes, now),
        ESCAPED
    );
}

#[test]
fn a_reported_escape_closes_when_nothing_answers() {
    let (mut input, now) = (Input::default(), Instant::now());
    assert_eq!(input.deadline(), None, "no timer without a question");
    let step = tap(&mut input, ESC, NONE, Escape::Reported, now);
    assert_eq!(step, esc_reported());
    assert_eq!(input.deadline(), Some(now + ESCAPE_TIMEOUT));
    assert_eq!(input.expired(now + ESCAPE_TIMEOUT / 2), None);
    assert_eq!(input.expired(now + ESCAPE_TIMEOUT), ESCAPED);
}

#[test]
fn an_answer_disarms_the_escape() {
    let (mut input, now) = (Input::default(), Instant::now());
    tap(&mut input, ESC, NONE, Escape::Reported, now);
    input.answered();
    assert_eq!(input.deadline(), None);
    let later = now + ESCAPE_TIMEOUT;
    let again = tap(&mut input, ESC, NONE, Escape::Reported, later);
    assert_eq!(again, esc_reported());
}

#[test]
fn a_second_escape_closes_only_after_the_grace() {
    let (mut input, now) = (Input::default(), Instant::now());
    tap(&mut input, ESC, NONE, Escape::Reported, now);
    let quick = now + ESCAPE_GRACE / 2;
    assert_eq!(
        tap(&mut input, ESC, NONE, Escape::Reported, quick),
        esc_reported()
    );
    let slow = now + ESCAPE_GRACE;
    assert_eq!(tap(&mut input, ESC, NONE, Escape::Reported, slow), ESCAPED);
}

#[test]
fn shift_escape_and_alt_f4_always_close() {
    let now = Instant::now();
    let shift = Modifiers {
        shift: true,
        ..NONE
    };
    let alt = Modifiers { alt: true, ..NONE };
    for (key, mods) in [(ESC, shift), (F4, alt)] {
        let step = tap(&mut Input::default(), key, mods, Escape::Reported, now);
        assert_eq!(step, ESCAPED);
    }
}

#[test]
fn keys_held_from_before_are_never_reported() {
    let (mut input, now) = (Input::default(), Instant::now());
    let repeat = Raw::KeyDown {
        key: ENTER,
        repeat: true,
    };
    assert_eq!(input.on(repeat, NONE, Escape::Closes, now), None);
    for key in [ENTER, ESC] {
        assert_eq!(input.on(Raw::KeyUp(key), NONE, Escape::Closes, now), None);
    }
}

#[test]
fn releases_and_lost_drags_count_only_after_a_press() {
    let (mut input, now) = (Input::default(), Instant::now());
    let up = Raw::Up(Button::Left, AT);
    assert_eq!(input.on(up, NONE, Escape::Closes, now), None);
    assert_eq!(input.on(Raw::CaptureLost, NONE, Escape::Closes, now), None);
    input.on(Raw::Down(Button::Left, AT, 1), NONE, Escape::Closes, now);
    assert!(input.dragging());
    assert_eq!(
        input.on(Raw::CaptureLost, NONE, Escape::Closes, now),
        Some(Step::Report(OverlayEvent::DragLost))
    );
    assert!(!input.dragging());
}

#[test]
fn focus_in_another_program_closes_at_once() {
    let step = Input::default().focus(Front::OtherProcess, Instant::now());
    assert_eq!(step, Some(Step::Close(CloseReason::FocusLost)));
}

#[test]
fn an_unnamed_window_of_ours_has_a_short_time_to_be_named() {
    for front in [Front::SameProcess, Front::Nobody] {
        let (mut input, now) = (Input::default(), Instant::now());
        assert_eq!(input.focus(front, now), None);
        assert_eq!(input.deadline(), Some(now + FOCUS_GRACE));
        let due = now + FOCUS_GRACE;
        assert_eq!(input.expired(due), Some(Step::CheckFocus));
        assert_eq!(
            input.focus(front, due),
            Some(Step::Close(CloseReason::FocusLost))
        );
        // Named in time, the doubt is gone.
        input.focus(front, now);
        input.focus(Front::Ours, now + Duration::from_millis(1));
        assert_eq!(input.deadline(), None);
    }
}
