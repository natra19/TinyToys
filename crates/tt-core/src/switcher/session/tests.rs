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

#[test]
fn columns_mode_keys_step_wrap_and_return_to_left_row() {
    // Col 0 ("a"): 10, 11, 12, 13, 14
    // Col 1 ("b"): 20
    // Col 2 ("c"): 30, 31, 32, 33
    let windows = list_of(&[
        (10, "a", "a0"),
        (11, "a", "a1"),
        (12, "a", "a2"),
        (13, "a", "a3"),
        (14, "a", "a4"),
        (20, "b", "b0"),
        (30, "c", "c0"),
        (31, "c", "c1"),
        (32, "c", "c2"),
        (33, "c", "c3"),
    ]);
    let start = Instant::now();
    let (mut s, _) = Session::open(windows, Open::Pinned, ALT, start);
    s.set_columns_mode(true);
    s.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    // Open::Pinned selects previous window (11, row 1 of col 0).
    assert_eq!(s.selected(), Some(11));

    // Down/Up wrap inside the column.
    s.on(Event::Arrow(Arrow::Down));
    s.on(Event::Arrow(Arrow::Down));
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(14)); // row 4 of col 0
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(10)); // wrapped to row 0
    s.on(Event::Arrow(Arrow::Up));
    assert_eq!(s.selected(), Some(14)); // wrapped back to row 4

    // Right from (col 0, row 4) into shorter col 1 (only 1 row -> 20), then Left right back
    // returns to the exact row left behind (14)!
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(20));
    s.on(Event::Arrow(Arrow::Left));
    assert_eq!(s.selected(), Some(14));

    // Stepping Right twice across short col 1 into col 2 preserves visual row 4 -> clamps to 33.
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(20));
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(33));

    // Right at last column wraps to first column; Left at first column wraps to last column.
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(14));
    s.on(Event::Arrow(Arrow::Left));
    assert_eq!(s.selected(), Some(33));

    // Scrolled column: first_row = 2, selected row 3 (visual row 1) -> Right picks row 1 of col 0 (11),
    // and immediate Left returns to exact scrolled row 33!
    s.set_column_first_row(2);
    s.on(Event::Arrow(Arrow::Down)); // clears return memory -> 30
    s.on(Event::Arrow(Arrow::Up)); // back to 33 (row 3, visual slot 3 - 2 = 1)
    assert_eq!(s.selected(), Some(33));
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(11)); // visual row 1 in col 0
    s.on(Event::Arrow(Arrow::Left));
    assert_eq!(s.selected(), Some(33)); // returned to row 3 of col 2!

    // Tab / Shift+Tab walk row by row down a column, then first row of the next column.
    s.on(Event::Tab { back: false });
    assert_eq!(s.selected(), Some(10));
    s.on(Event::Tab { back: false });
    assert_eq!(s.selected(), Some(11));
    s.on(Event::Tab { back: true });
    assert_eq!(s.selected(), Some(10));
    s.on(Event::Tab { back: true });
    assert_eq!(s.selected(), Some(33));

    // Two-row bands: Down past last row of upper-row col 0 goes to lower-row col 2,
    // and Down past last row of lower-row col 2 wraps back to upper-row col 0!
    // Suppose top band has 2 cols (0, 1) and bottom band has 1 col (2).
    s.set_column_bands(0, 2, 1);
    s.on(Event::Tab { back: false }); // 10 (col 0, row 0)
    assert_eq!(s.selected(), Some(10));
    // Up at outer top edge of col 0 wraps to last row of col 2 below it (33).
    s.on(Event::Arrow(Arrow::Up));
    assert_eq!(s.selected(), Some(33));
    // Down at outer bottom edge of col 2 wraps to first row of col 0 above it (10).
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(10));
    // Step down to last row of col 0 (14), then Down crosses into col 2 row 0 (30).
    for _ in 0..4 {
        s.on(Event::Arrow(Arrow::Down));
    }
    assert_eq!(s.selected(), Some(14));
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(30));
    // Up from col 2 row 0 goes back to last row of col 0 above it (14).
    s.on(Event::Arrow(Arrow::Up));
    assert_eq!(s.selected(), Some(14));
}

#[test]
fn folded_list_mode_keys_folding_and_app_digits() {
    // App 0 ("a"): 10, 11
    // App 1 ("b"): 20 (single window, never unfolds)
    // App 2 ("c"): 30, 31, 32
    let windows = list_of(&[
        (10, "a", "a0"),
        (11, "a", "a1"),
        (20, "b", "b0"),
        (30, "c", "c0"),
        (31, "c", "c1"),
        (32, "c", "c2"),
    ]);
    let start = Instant::now();
    let (mut s, _) = Session::open(windows, Open::Pinned, ALT, start);
    s.set_fold_apps(true);
    s.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    assert_eq!(s.selected(), Some(11)); // previous window
    assert!(!s.on_app_line());

    // Down steps window-by-window across apps (11 -> 20 -> 30).
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(20));
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(30));
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected(), Some(31));

    // Left folds back to app 2's header line (most recent window = 30).
    s.on(Event::Arrow(Arrow::Left));
    assert!(s.on_app_line());
    assert_eq!(s.selected(), Some(30));

    // Right unfolds app 2 again.
    s.on(Event::Arrow(Arrow::Right));
    assert!(!s.on_app_line());
    assert_eq!(s.selected(), Some(30));

    // Left folds again, then Down skips past folded app 2 straight to app 0 (10).
    s.on(Event::Arrow(Arrow::Left));
    assert!(s.on_app_line());
    s.on(Event::Arrow(Arrow::Down));
    assert!(!s.on_app_line());
    assert_eq!(s.selected(), Some(10));

    // Left on a folded app line + Enter switches to its most recent window.
    s.on(Event::Arrow(Arrow::Left));
    assert!(s.on_app_line());
    assert_eq!(s.selected(), Some(10));
    let effects = s.on(Event::Enter { composing: false });
    assert_eq!(effects, [Effect::Switch(10)]);

    // Digits 1..=9 switch to the most recent window of app N (app 3 = window 30, not flat idx 2 = 20!).
    let (mut s2, _) = Session::open(
        list_of(&[
            (10, "a", "a0"),
            (11, "a", "a1"),
            (20, "b", "b0"),
            (30, "c", "c0"),
            (31, "c", "c1"),
        ]),
        Open::Pinned,
        ALT,
        start,
    );
    s2.set_fold_apps(true);
    s2.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    assert_eq!(
        s2.on(Event::Digit {
            digit: 3,
            alt: true
        }),
        [Effect::Switch(30)]
    );
    assert!(s2.hint().contains("Alt+1\u{2013}9 for app"));
}

#[test]
fn tabs_navigation_search_and_switch_effects() {
    use super::super::{WindowTab, WindowTabs};

    let windows = list_of(&[
        (10, "Chrome", "Work"),
        (11, "Chrome", "Research"),
        (20, "Code", "main.rs"),
    ]);
    let start = Instant::now();
    let (mut s, _) = Session::open(windows, Open::Pinned, ALT, start);
    s.set_columns_mode(true);
    s.set_tabs_enabled(true);
    s.on(Event::FocusGained {
        held: NONE,
        now: start,
    });
    assert_eq!(s.selected(), Some(11));

    let tabs = WindowTabs {
        items: vec![
            WindowTab {
                title: "Docs".into(),
                active: false,
            },
            WindowTab {
                title: "Ghi chú sprint".into(),
                active: true,
            },
            WindowTab {
                title: "Issues".into(),
                active: false,
            },
        ],
        truncated: false,
    };
    assert!(s.set_window_tabs(11, tabs));

    // Right enters active tab (index 1); Left returns to window row.
    s.on(Event::Arrow(Arrow::Right));
    assert_eq!(s.selected(), Some(11));
    assert_eq!(s.selected_tab(), Some(1));
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected_tab(), Some(2));
    s.on(Event::Arrow(Arrow::Left));
    assert_eq!(s.selected_tab(), None);

    // Tab walks window-by-window (11 -> 20), skipping tabs.
    s.on(Event::Tab { back: false });
    assert_eq!(s.selected(), Some(20));
    assert_eq!(s.selected_tab(), None);

    // Search matches known tab title with diacritic folding.
    s.on(Event::QueryChanged("ghi chu".into()));
    assert_eq!(s.view().flat(), [11]);
    assert_eq!(s.visible_tab_indices(11), [1]);
    s.on(Event::Arrow(Arrow::Down));
    assert_eq!(s.selected_tab(), Some(1));
    assert_eq!(
        s.on(Event::Enter { composing: false }),
        [Effect::SwitchTab { window: 11, tab: 1 }]
    );
}
