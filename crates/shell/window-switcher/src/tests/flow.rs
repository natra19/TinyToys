//! The state table of the spec, driven through the hotkey entry and the real key handler.

use slint::ComponentHandle;
use slint::winit_030::winit::keyboard::{KeyCode, NamedKey};
use tt_core::Modifiers;
use tt_core::switcher::{Mode, Open, text};
use tt_win::windows_list::WindowState;

use super::fake::{Harness, OURS, chord, four, named, snapshot};
use crate::system::Loaded;
use crate::ui::SwitcherData;

fn mode(h: &Harness) -> Mode {
    h.opening().session.borrow().mode()
}

#[test]
fn a_quick_tap_switches_and_paints_nothing() {
    let h = Harness::new(four());
    h.fake.held.set(Modifiers::NONE);
    h.press(Open::Forward);
    h.ready();
    assert!(!h.switcher.is_open());
    assert_eq!(h.log(), [format!("activate {OURS}"), "activate 2".into()]);
    h.advance(1000);
    assert!(h.logged("reveal").is_empty() && h.logged("preview").is_empty());
}

#[test]
fn the_window_is_painted_250_ms_after_the_press() {
    let h = Harness::open(four());
    h.advance(249);
    assert!(h.logged("reveal").is_empty());
    h.advance(2);
    assert_eq!(h.logged("reveal"), ["reveal"]);
    let ui = &h.opening().ui.clone_strong();
    assert!(ui.global::<SwitcherData<'_>>().get_entered());
}

#[test]
fn another_press_paints_at_once_and_moves_back_and_forth() {
    let h = Harness::open(four());
    assert_eq!(h.selected(), Some(2));
    h.press(Open::Forward);
    assert_eq!((h.selected(), h.logged("reveal").len()), (Some(4), 1));
    h.press(Open::Backward);
    assert_eq!(h.selected(), Some(2));
}

#[test]
fn releasing_the_modifiers_switches_and_then_closes() {
    let h = Harness::open(four());
    h.press(Open::Forward);
    h.release_alt();
    assert!(!h.switcher.is_open());
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 4")
    );
}

#[test]
fn a_synthetic_release_counts_for_nothing() {
    let h = Harness::open(four());
    h.fake.held.set(Modifiers::NONE);
    let mut release = named(NamedKey::Alt, false);
    release.synthetic = true;
    h.stroke(release);
    assert_eq!(mode(&h), Mode::Held);
}

#[test]
fn a_digit_switches_to_the_app_in_list_and_to_the_window_in_columns() {
    // In folded List, digit 3 stands for app 3 (Mail -> window 4).
    let h = Harness::open(four());
    assert!(h.digit(KeyCode::Digit3));
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 4")
    );
    assert!(!h.switcher.is_open());

    // In Columns, digit 3 stands for the 3rd window in flat order (1, 3, 2, 4 -> window 2).
    std::thread::spawn(|| {
        let h = Harness::new(four());
        h.host.layout.set(crate::SwitcherLayout::Columns);
        h.press(Open::Forward);
        h.ready();
        assert!(h.digit(KeyCode::Digit3));
        assert_eq!(
            h.logged("activate").last().map(String::as_str),
            Some("activate 2")
        );
        assert!(!h.switcher.is_open());
    })
    .join()
    .expect("columns digit");
}

#[test]
fn a_letter_starts_search_and_release_no_longer_switches() {
    let h = Harness::open(four());
    assert!(h.character("g"));
    assert!(h.character("h"));
    assert_eq!(mode(&h), Mode::Search);
    let data_query = h.opening().ui.global::<SwitcherData<'_>>().get_query();
    assert_eq!((data_query.as_str(), h.selected()), ("gh", Some(3)));
    h.release_alt();
    assert_eq!(mode(&h), Mode::Search);
    // without Alt the text field takes the keys
    assert!(!h.character("i"));
    assert!(h.key(NamedKey::Enter));
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 3")
    );
}

#[test]
fn enter_without_a_match_does_nothing_and_escape_returns() {
    let h = Harness::open(four());
    for letter in ["z", "z"] {
        h.character(letter);
    }
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    assert_eq!(data.get_empty_title(), "No windows match \"zz\"");
    h.key(NamedKey::Enter);
    assert!(h.switcher.is_open());
    h.key(NamedKey::Escape);
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 1")
    );
    assert!(!h.switcher.is_open());
}

#[test]
fn typing_in_the_field_filters() {
    let h = Harness::open(four());
    h.left_ctrl();
    h.release_alt();
    let ui = h.opening().ui.clone_strong();
    for text in ["i", "n"] {
        use slint::platform::WindowEvent;
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
    }
    assert_eq!(h.opening().session.borrow().query(), "in");
    assert_eq!(h.selected(), Some(4));
}

#[test]
fn arrows_move_between_apps_and_windows() {
    // Folded List: Down/Up step window by window, Left folds a multi-window app, Right unfolds.
    let h = Harness::open(four());
    // Flat order: Editor(1, 3), Browser(2), Mail(4); starts on 2.
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.selected(), Some(4));
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.selected(), Some(1));
    h.key(NamedKey::ArrowDown);
    assert_eq!(h.selected(), Some(3));
    // Left folds Editor back to its app line (most recent window = 1).
    h.key(NamedKey::ArrowLeft);
    assert_eq!(h.selected(), Some(1));
    assert!(h.opening().session.borrow().on_app_line());
    // Right unfolds Editor again.
    h.key(NamedKey::ArrowRight);
    assert!(!h.opening().session.borrow().on_app_line());
    assert_eq!(h.selected(), Some(1));
}

#[test]
fn left_ctrl_pins_unless_it_is_part_of_altgr() {
    let h = Harness::open(four());
    h.fake.right_alt.set(true);
    h.left_ctrl();
    assert_eq!(mode(&h), Mode::Held);
    h.fake.right_alt.set(false);
    h.left_ctrl();
    assert_eq!(mode(&h), Mode::Search);
}

#[test]
fn a_click_in_the_search_field_pins_and_a_click_on_a_row_switches() {
    let h = Harness::open(four());
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    data.invoke_search_clicked();
    assert_eq!(mode(&h), Mode::Search);
    data.invoke_item_clicked(3);
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 4")
    );
}

#[test]
fn the_pin_hotkey_opens_painted_and_searching() {
    let h = Harness::new(four());
    h.press(Open::Pinned);
    h.ready();
    assert_eq!(mode(&h), Mode::Search);
    assert_eq!(h.logged("reveal").len(), 1);
}

#[test]
fn losing_the_focus_closes_without_activating_anything() {
    let h = Harness::open(four());
    let before = h.logged("activate").len();
    // a late report while our window is still in front is not a loss
    let opening = h.opening();
    h.switcher.0.unfocused(&opening);
    assert!(h.switcher.is_open());
    h.fake.front.set(4);
    h.switcher.0.unfocused(&opening);
    assert!(!h.switcher.is_open());
    assert_eq!(h.logged("activate").len(), before);
}

#[test]
fn without_the_focus_it_gives_up_after_600_ms() {
    let h = Harness::new(four());
    h.fake.refusing.borrow_mut().insert(OURS);
    h.press(Open::Forward);
    h.ready();
    for _ in 0..25 {
        h.advance(30);
    }
    assert!(!h.switcher.is_open());
    assert_eq!(*h.host.notices.borrow(), [text::COULD_NOT_OPEN]);
}

#[test]
fn each_failure_shows_its_message_and_stays_open() {
    let cases = [
        (
            Some(WindowState::Gone),
            false,
            "That window has closed: Release plan",
        ),
        (Some(WindowState::Hung), false, text::NOT_RESPONDING),
        (None, true, text::RUNS_AS_ADMINISTRATOR),
        (None, false, text::SWITCH_FAILED),
    ];
    i_slint_backend_testing::init_no_event_loop();
    for (state, elevated, message) in cases {
        let h = Harness::on_this_platform(four());
        h.press(Open::Forward);
        h.ready();
        h.fake.refusing.borrow_mut().insert(2);
        if let Some(state) = state {
            h.fake.states.borrow_mut().insert(2, state);
        }
        if elevated {
            h.fake.elevated.borrow_mut().insert(2);
        }
        h.release_alt();
        let ui = h.opening().ui.clone_strong();
        assert_eq!(ui.global::<SwitcherData<'_>>().get_message(), message);
        assert_eq!(mode(&h), Mode::Search);
        assert_eq!(
            h.logged("activate").last(),
            Some(&format!("activate {OURS}"))
        );
        assert_eq!(h.logged("reveal").len(), 1);
        h.switcher.close();
        h.settle();
    }
}

#[test]
fn it_closes_when_the_focus_cannot_be_taken_back() {
    let h = Harness::open(four());
    h.fake.refusing.borrow_mut().extend([2, OURS]);
    h.release_alt();
    assert!(!h.switcher.is_open());
}

#[test]
fn cancel_and_an_open_popup_return_to_the_popups_window() {
    let h = Harness::new(four());
    h.host.popup_origin.set(Some(4));
    h.host.excluded.borrow_mut().push(2);
    h.press(Open::Forward);
    h.ready();
    // 4 counts as the foreground window, and 2 is not listed
    assert_eq!(h.opening().session.borrow().list().len(), 3);
    assert_eq!(h.switcher.window(), Some(OURS));
    h.switcher.cancel();
    assert_eq!(
        h.logged("activate").last().map(String::as_str),
        Some("activate 4")
    );
    assert!(!h.switcher.is_open());
}

#[test]
fn with_no_windows_it_says_so_and_a_release_closes() {
    let h = Harness::open(snapshot(&[]));
    let ui = h.opening().ui.clone_strong();
    let data = ui.global::<SwitcherData<'_>>();
    assert_eq!(data.get_empty_title(), text::NO_WINDOWS);
    h.release_alt();
    assert!(!h.switcher.is_open());
}

#[test]
fn a_list_that_cannot_be_read_gives_a_notice() {
    let h = Harness::new(four());
    *h.fake.windows.borrow_mut() = None;
    h.press(Open::Forward);
    assert!(!h.switcher.is_open());
    assert_eq!(*h.host.notices.borrow(), [text::COULD_NOT_LIST]);
}

#[test]
fn a_panic_closes_the_switcher_and_goes_no_further() {
    let h = Harness::open(four());
    h.fake.explosive.set(2);
    h.release_alt();
    assert!(!h.switcher.is_open());
    h.settle();
}

#[test]
fn closing_fades_in_steps_only_when_painted_with_motion() {
    let h = Harness::open(four());
    h.press(Open::Forward);
    h.release_alt();
    for _ in 0..6 {
        h.advance(16);
    }
    assert_eq!(
        h.logged("alpha"),
        ["alpha 204", "alpha 153", "alpha 102", "alpha 51"]
    );
}

#[test]
fn without_animation_effects_nothing_fades() {
    let h = Harness::new(four());
    h.fake.motion.set(false);
    h.press(Open::Pinned);
    h.ready();
    h.switcher.close();
    h.advance(100);
    assert!(h.logged("alpha").is_empty());
}

#[test]
fn slow_facts_rename_the_apps_and_late_results_are_dropped() {
    let h = Harness::open(four());
    let mut full = four();
    for window in &mut full.windows {
        window.display_name = Some("Named".into());
    }
    let deliver = h.fake.deliver.borrow_mut().take().expect("loading");
    deliver(Loaded::Facts(Box::new(full.clone())));
    let opening = h.opening();
    // the event loop would call this
    opening.ui.global::<SwitcherData<'_>>().invoke_loaded();
    assert_eq!(opening.session.borrow().list().apps[0].name, "Named");
    drop(opening);
    h.switcher.close();
    h.advance(100);
    deliver(Loaded::Facts(Box::new(full)));
    assert!(!h.switcher.is_open());
}

#[test]
fn a_hotkey_before_the_window_exists_is_not_lost() {
    let h = Harness::new(four());
    h.press(Open::Forward);
    h.switcher.press(Open::Forward, chord(), h.fake.now.get());
    h.ready();
    assert_eq!(h.selected(), Some(4));
    assert_eq!(h.logged("reveal").len(), 1);
}

#[test]
fn clicking_settings_in_search_mode_closes_first_without_switching_or_restoring() {
    use std::cell::Cell;
    use std::rc::Rc;

    use i_slint_backend_testing::ElementQuery;

    let h = Harness::new(four());
    let closed_before_host = Rc::new(Cell::new(false));
    let flag = closed_before_host.clone();
    let inner = h.switcher.0.clone();
    *h.host.on_open_settings.borrow_mut() = Some(Box::new(move || {
        flag.set(inner.current().is_none());
    }));

    h.press(Open::Pinned);
    h.ready();
    let ui = h.opening().ui.clone_strong();
    let gear = ElementQuery::from_root(&ui)
        .match_predicate(|e| e.accessible_id().as_deref() == Some("sw-open-settings"))
        .find_first()
        .expect("settings button");
    assert_eq!(
        gear.accessible_label().as_deref(),
        Some("Quick Switch settings")
    );

    gear.invoke_accessible_default_action();
    h.advance(120);
    assert!(!h.switcher.is_open());
    assert!(
        closed_before_host.get(),
        "Quick Switch must close before asking the host for settings"
    );
    assert_eq!(h.host.settings_opened.get(), 1);
    // Only the switcher itself was activated on open: neither selected (2) nor original (1).
    assert_eq!(h.logged("activate"), [format!("activate {OURS}")]);
}

#[test]
fn clicking_settings_while_alt_is_held_closes_and_releasing_alt_switches_nothing() {
    use i_slint_backend_testing::ElementQuery;
    use slint::LogicalPosition;
    use slint::platform::{PointerEventButton, WindowEvent};

    let h = Harness::open(four());
    h.advance(260);
    assert_eq!(mode(&h), Mode::Held);
    let opening = h.opening();
    let ui = opening.ui.clone_strong();
    let gear = ElementQuery::from_root(&ui)
        .match_predicate(|e| e.accessible_id().as_deref() == Some("sw-open-settings"))
        .find_first()
        .expect("settings button");
    let (at, size) = (gear.absolute_position(), gear.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;

    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    assert!(!h.switcher.is_open());
    assert_eq!(h.host.settings_opened.get(), 1);

    // Releasing Alt while the closing fade is still running must not switch to any window.
    h.advance(16);
    h.fake.held.set(Modifiers::NONE);
    let release = named(NamedKey::Alt, false);
    h.switcher.0.guard(|inner| {
        let _ = inner.key(&opening, &release);
    });
    h.advance(120);
    assert!(!h.switcher.is_open());
    assert_eq!(h.logged("activate"), [format!("activate {OURS}")]);
}
