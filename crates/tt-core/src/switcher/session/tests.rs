use std::time::{Duration, Instant};

use super::*;
use crate::switcher::list::tests::list_of;

const ALT: Modifiers = Modifiers::ALT;
const NONE: Modifiers = Modifiers::NONE;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Flat list 1, 3, 2, 4; previous is 2.
fn list() -> WindowList {
    list_of(&[
        (1, "a", "one"),
        (2, "b", "two"),
        (3, "a", "Ghi chú"),
        (4, "c", "four"),
    ])
}

fn opened(open: Open) -> (Session, Instant) {
    let start = Instant::now();
    (Session::open(list(), open, ALT, start).0, start)
}

fn held() -> Session {
    let (mut s, start) = opened(Open::Forward);
    s.on(Event::FocusGained {
        held: ALT,
        now: start,
    });
    s
}

fn search() -> Session {
    let mut s = held();
    s.on(Event::LeftCtrlPressed { altgr: false });
    s
}

fn release(still_held: Modifiers) -> Event {
    Event::ModifierReleased {
        still_held,
        synthetic: false,
    }
}

#[test]
fn opening_takes_the_focus_and_selects_by_hotkey() {
    let start = Instant::now();
    let (s, effects) = Session::open(list(), Open::Forward, ALT, start);
    assert_eq!(effects, [Effect::TakeFocus]);
    assert_eq!(
        (s.mode(), s.selected(), s.painted()),
        (Mode::Pending, Some(2), false)
    );
    assert_eq!(opened(Open::Backward).0.selected(), Some(4));
    let (s, effects) = Session::open(list(), Open::Pinned, ALT, start);
    assert_eq!(
        effects,
        [Effect::TakeFocus, Effect::Paint, Effect::FocusSearch]
    );
    assert_eq!((s.mode(), s.selected()), (Mode::Search, Some(2)));
}

#[test]
fn a_quick_tap_switches_and_paints_nothing() {
    let (mut s, start) = opened(Open::Forward);
    let effects = s.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    assert_eq!(effects, [Effect::Switch(2)]);
    assert_eq!(s.on(Event::Switched), [Effect::Close]);
    assert_eq!(s.mode(), Mode::Closed);
    assert!(!s.painted());
    assert!(s.on(Event::Hotkey(Open::Forward)).is_empty());
}

#[test]
fn the_paint_delay_counts_from_the_key_press() {
    let (mut s, start) = opened(Open::Forward);
    let effects = s.on(Event::FocusGained {
        held: ALT,
        now: start + ms(70),
    });
    assert_eq!(effects, [Effect::StartPaintTimer(ms(180))]);
    assert_eq!(s.mode(), Mode::Held);
    assert_eq!(s.on(Event::PaintDelayElapsed), [Effect::Paint]);
    assert!(s.on(Event::PaintDelayElapsed).is_empty());
}

#[test]
fn focus_is_retried_until_600_ms_after_the_press() {
    let (mut s, start) = opened(Open::Forward);
    let missing = |s: &mut Session, at| {
        s.on(Event::FocusMissing {
            now: start + ms(at),
        })
    };
    assert_eq!(missing(&mut s, 599), [Effect::RetryFocus(FOCUS_RETRY)]);
    assert_eq!(missing(&mut s, 600), [Effect::CouldNotOpen, Effect::Close]);
    assert!(
        held()
            .on(Event::FocusMissing {
                now: start + ms(900)
            })
            .is_empty()
    );
}

#[test]
fn pending_ignores_keys_and_focus_loss_but_takes_hotkeys() {
    let (mut s, start) = opened(Open::Forward);
    for event in [
        release(NONE),
        Event::FocusLost,
        Event::Enter { composing: false },
    ] {
        assert!(s.on(event).is_empty());
    }
    assert_eq!(
        s.on(Event::Hotkey(Open::Forward)),
        [Effect::Paint, Effect::Refresh]
    );
    assert_eq!((s.mode(), s.selected()), (Mode::Pending, Some(4)));
    // Already painted: no paint timer.
    assert!(
        s.on(Event::FocusGained {
            held: ALT,
            now: start
        })
        .is_empty()
    );
    assert_eq!(s.mode(), Mode::Held);
}

#[test]
fn hotkeys_step_through_the_flat_list_and_wrap() {
    let mut s = held();
    assert_eq!(
        s.on(Event::Hotkey(Open::Forward)),
        [Effect::Paint, Effect::Refresh]
    );
    assert_eq!(s.selected(), Some(4));
    s.on(Event::Hotkey(Open::Forward));
    assert_eq!(s.selected(), Some(1));
    s.on(Event::Hotkey(Open::Backward));
    assert_eq!(s.selected(), Some(4));
}

#[test]
fn releasing_every_modifier_of_the_hotkey_switches() {
    let mut s = held();
    assert_eq!(s.on(release(NONE)), [Effect::Switch(2)]);
    let synthetic = Event::ModifierReleased {
        still_held: NONE,
        synthetic: true,
    };
    assert!(held().on(synthetic).is_empty());
    // Shift going up does not release Alt.
    assert!(held().on(release(ALT)).is_empty());

    let start = Instant::now();
    let both = Modifiers::WIN | Modifiers::ALT;
    for first in [Modifiers::WIN, ALT] {
        let mut s = Session::open(list(), Open::Forward, both, start).0;
        s.on(Event::FocusGained {
            held: both,
            now: start,
        });
        assert!(s.on(release(first)).is_empty());
        assert_eq!(s.on(release(NONE)), [Effect::Switch(2)]);
    }
}

#[test]
fn held_keys_move_switch_or_start_searching() {
    let mut s = held();
    assert_eq!(
        s.on(Event::Arrow(Arrow::Left)),
        [Effect::Paint, Effect::Refresh]
    );
    assert_eq!(s.selected(), Some(1));
    assert_eq!(
        held().on(Event::Digit {
            digit: 2,
            alt: true
        }),
        [Effect::Switch(3)]
    );
    assert!(
        held()
            .on(Event::Digit {
                digit: 9,
                alt: true
            })
            .is_empty()
    );
    assert!(held().on(Event::Tab { back: false }).is_empty());
    assert_eq!(
        held().on(Event::Enter { composing: false }),
        [Effect::Switch(2)]
    );
    assert!(held().on(Event::Enter { composing: true }).is_empty());
    assert_eq!(held().on(Event::Clicked(4)), [Effect::Switch(4)]);
    assert_eq!(
        held().on(Event::Escape),
        [Effect::RestoreOriginal, Effect::Close]
    );
    assert_eq!(held().on(Event::FocusLost), [Effect::Close]);

    let mut s = held();
    let effects = s.on(Event::Letter("g".into()));
    assert_eq!(effects[..2], [Effect::Paint, Effect::FocusSearch]);
    assert_eq!(
        (s.mode(), s.query(), s.selected()),
        (Mode::Search, "g", Some(3))
    );
}

#[test]
fn left_ctrl_and_the_search_field_pin_but_altgr_does_not() {
    for event in [
        Event::LeftCtrlPressed { altgr: false },
        Event::SearchClicked,
        Event::Hotkey(Open::Pinned),
    ] {
        let mut s = held();
        let effects = s.on(event);
        assert_eq!(
            effects,
            [Effect::Paint, Effect::FocusSearch, Effect::Refresh]
        );
        assert_eq!(s.mode(), Mode::Search);
    }
    let mut s = held();
    assert!(s.on(Event::LeftCtrlPressed { altgr: true }).is_empty());
    assert_eq!(s.mode(), Mode::Held);
}

#[test]
fn search_mode_ignores_releases_and_edits_the_query() {
    let mut s = search();
    assert!(s.on(release(NONE)).is_empty());
    assert!(s.on(Event::LeftCtrlPressed { altgr: false }).is_empty());
    s.on(Event::QueryChanged("ghi chu".into()));
    assert_eq!(s.selected(), Some(3));
    assert!(s.hint().starts_with("1 of 4 \u{b7} Enter"));
    s.on(Event::Backspace);
    s.on(Event::Letter("u".into()));
    assert_eq!(s.query(), "ghi chu");
    s.on(Event::QueryChanged("zzz".into()));
    assert_eq!(s.selected(), None);
    assert_eq!(
        s.empty_block().map(|b| b.0),
        Some("No windows match \"zzz\"".into())
    );
    assert!(s.on(Event::Enter { composing: false }).is_empty());
    assert!(s.on(Event::Hotkey(Open::Forward)).is_empty());
}

#[test]
fn search_mode_keys() {
    assert!(
        search()
            .on(Event::Digit {
                digit: 1,
                alt: false
            })
            .is_empty()
    );
    assert_eq!(
        search().on(Event::Digit {
            digit: 1,
            alt: true
        }),
        [Effect::Switch(1)]
    );
    assert_eq!(
        search().on(Event::Enter { composing: false }),
        [Effect::Switch(2)]
    );
    assert!(search().on(Event::Enter { composing: true }).is_empty());
    assert_eq!(search().on(Event::Clicked(4)), [Effect::Switch(4)]);
    assert_eq!(
        search().on(Event::Escape),
        [Effect::RestoreOriginal, Effect::Close]
    );
    assert_eq!(search().on(Event::FocusLost), [Effect::Close]);
    let mut s = search();
    assert_eq!(s.on(Event::Tab { back: false }), [Effect::Refresh]);
    s.on(Event::Tab { back: true });
    s.on(Event::Hotkey(Open::Backward));
    assert_eq!(s.selected(), Some(3));
    s.on(Event::Arrow(Arrow::Up));
    assert_eq!(s.selected(), Some(1));
}

#[test]
fn nothing_counts_while_switching() {
    let mut s = search();
    s.on(Event::Enter { composing: false });
    for event in [
        Event::FocusLost,
        Event::Escape,
        release(NONE),
        Event::Hotkey(Open::Forward),
    ] {
        assert!(s.on(event).is_empty());
    }
    assert_eq!(s.mode(), Mode::Switching(2));
}

#[test]
fn a_failed_quick_tap_shows_the_message_until_the_selection_changes() {
    let (mut s, start) = opened(Open::Forward);
    s.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    let effects = s.on(Event::SwitchFailed(SwitchFailure::Elevated));
    assert_eq!(
        effects,
        [
            Effect::Paint,
            Effect::TakeFocus,
            Effect::FocusSearch,
            Effect::Refresh
        ]
    );
    assert_eq!(s.message(), Some(text::RUNS_AS_ADMINISTRATOR));
    assert!(
        s.on(Event::FocusGained {
            held: NONE,
            now: start
        })
        .is_empty()
    );
    assert_eq!(s.mode(), Mode::Search);
    s.on(Event::Tab { back: false });
    assert_eq!(s.message(), None);
}

#[test]
fn it_closes_when_the_focus_cannot_be_taken_back_after_a_failure() {
    let mut s = search();
    s.on(Event::Enter { composing: false });
    s.on(Event::SwitchFailed(SwitchFailure::Other));
    let now = Instant::now();
    assert_eq!(s.on(Event::FocusMissing { now }), [Effect::Close]);
    assert_eq!(s.mode(), Mode::Closed);

    // taken back: a later report of a missing focus changes nothing
    let mut s = search();
    s.on(Event::Enter { composing: false });
    s.on(Event::SwitchFailed(SwitchFailure::Other));
    s.on(Event::FocusGained { held: NONE, now });
    assert!(s.on(Event::FocusMissing { now }).is_empty());
    assert_eq!(s.mode(), Mode::Search);
}

#[test]
fn a_closed_window_is_removed_and_its_neighbour_selected() {
    let mut s = search();
    s.on(Event::Enter { composing: false });
    s.on(Event::SwitchFailed(SwitchFailure::Closed));
    assert_eq!(s.message(), Some("That window has closed: two"));
    assert_eq!((s.list().len(), s.selected()), (3, Some(4)));
    for (failure, message) in [
        (SwitchFailure::NotResponding, text::NOT_RESPONDING),
        (SwitchFailure::Other, text::SWITCH_FAILED),
    ] {
        s.on(Event::Enter { composing: false });
        s.on(Event::SwitchFailed(failure));
        assert_eq!(s.message(), Some(message));
    }
    s.on(Event::QueryChanged("o".into()));
    assert_eq!(s.message(), None);
}

#[test]
fn with_no_windows_a_release_closes() {
    let start = Instant::now();
    let (mut s, _) = Session::open(list_of(&[]), Open::Forward, ALT, start);
    s.on(Event::FocusGained {
        held: ALT,
        now: start,
    });
    assert_eq!(s.empty_block().map(|b| b.1), Some(text::NO_WINDOWS_HELP));
    assert!(s.on(Event::Hotkey(Open::Forward)).contains(&Effect::Paint));
    assert_eq!(
        s.on(release(NONE)),
        [Effect::RestoreOriginal, Effect::Close]
    );
}

#[test]
fn hints_name_the_modifiers() {
    assert!(held().hint().starts_with("Release Alt to switch"));
    let hint = text::hold_hint(Modifiers::WIN | ALT);
    assert!(hint.starts_with("Release Win+Alt to switch"));
    assert_eq!(search().hint(), text::search_hint(None));
}
