//! The window without a screen: keys, what is shown and what is reported.

use std::cell::RefCell;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::{Key, WindowEvent};
use slint::{Model, SharedString};
use tt_core::Rgb;

use super::*;

type Events = Rc<RefCell<Vec<PopupEvent>>>;

fn appearance() -> Appearance {
    Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    }
}

fn current() -> Current {
    Current {
        source: "Text, 3 characters".into(),
        formats: vec![Format::PlainText, Format::Json],
        private: false,
        cannot_restore: false,
        message: None,
        collected: 0,
    }
}

fn item(id: &str, preview: &str) -> HistoryRow {
    HistoryRow {
        id: id.into(),
        kind: RowKind::Text,
        preview: preview.into(),
        time: "2 min".into(),
        thumbnail: None,
    }
}

/// Lets `changed` handlers and the event queue run.
fn settle() {
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(200));
}

fn open(current: Current) -> (Popup, Events) {
    i_slint_backend_testing::init_no_event_loop();
    let events = Events::default();
    let seen = events.clone();
    let popup =
        Popup::build(current, &appearance(), move |e| seen.borrow_mut().push(e)).expect("popup");
    popup.shared.window().show().expect("show");
    popup.shared.grab_focus();
    // what `present` does once the window has the keyboard
    popup.shared.focused();
    settle();
    (popup, events)
}

fn press(popup: &Popup, key: impl Into<SharedString>) {
    let text = key.into();
    let window = popup.shared.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    settle();
}

fn find(popup: &Popup, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(popup.shared.component())
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn take(events: &Events) -> Vec<PopupEvent> {
    std::mem::take(&mut events.borrow_mut())
}

fn in_current(current: Current) -> (Popup, Events) {
    let (popup, events) = open(current);
    press(&popup, Key::Tab);
    take(&events);
    (popup, events)
}

fn in_history(history: HistoryState) -> (Popup, Events) {
    let (popup, events) = open(current());
    popup.set_history(history);
    settle();
    take(&events);
    (popup, events)
}

fn two_items() -> HistoryState {
    HistoryState::Items(vec![item("a", "alpha"), item("b", "bravo")])
}

#[test]
fn current_lists_the_formats_and_keys_move_and_paste() {
    let (popup, events) = open(current());
    assert_eq!(take(&events), [PopupEvent::HistoryOpened]);
    press(&popup, Key::Tab);
    assert_eq!(
        take(&events),
        [PopupEvent::PreviewWanted(PreviewTarget::Current(
            Format::PlainText
        ))]
    );
    let first = find(&popup, "popup-format-plain-text").expect("row");
    assert_eq!(first.accessible_item_selected(), Some(true));
    press(&popup, Key::DownArrow);
    let json = PreviewTarget::Current(Format::Json);
    assert_eq!(take(&events), [PopupEvent::PreviewWanted(json.clone())]);
    popup.set_preview(&json, Ok("[1]".into()));
    settle();
    let preview = find(&popup, "popup-preview").expect("preview");
    assert_eq!(preview.accessible_value().as_deref(), Some("[1]"));
    press(&popup, Key::Return);
    press(&popup, "1");
    // the second paste is not sent
    assert_eq!(take(&events), [PopupEvent::Paste(json)]);
}

#[test]
fn escape_reports_closed_once() {
    let (popup, events) = open(current());
    take(&events);
    press(&popup, Key::Escape);
    press(&popup, Key::Escape);
    popup.shared.close(CloseReason::FocusLost);
    settle();
    assert_eq!(take(&events), [PopupEvent::Closed(CloseReason::Escape)]);
}

#[test]
fn app_settings_button_closes_the_popup_without_pasting() {
    let (popup, events) = in_current(current());
    let button = find(&popup, "popup-app-settings").expect("settings button");
    assert_eq!(
        button.accessible_role(),
        Some(i_slint_backend_testing::AccessibleRole::Button)
    );
    assert_eq!(
        button.accessible_label().as_deref(),
        Some("Advanced Copy settings")
    );
    button.invoke_accessible_default_action();
    settle();
    assert!(popup.shared.is_closed());
    assert_eq!(take(&events), [PopupEvent::OpenAppSettings]);
    // closed once: no paste or duplicate close afterwards
    press(&popup, Key::Return);
    press(&popup, Key::Escape);
    assert_eq!(take(&events), []);
}

#[test]
fn a_dropped_popup_reports_nothing() {
    let (popup, events) = open(current());
    take(&events);
    popup.shared.close(CloseReason::FocusLost);
    drop(popup);
    settle();
    assert_eq!(take(&events), []);
}

#[test]
fn private_and_unrestorable_content_are_said_so() {
    let (popup, events) = open(Current {
        private: true,
        cannot_restore: true,
        collected: 2,
        ..current()
    });
    // nothing to read: it opens on Current
    assert_eq!(take(&events), []);
    let preview = find(&popup, "popup-preview").expect("preview");
    assert_eq!(
        preview.accessible_value().as_deref(),
        Some("Private content. Preview hidden.")
    );
    assert!(find(&popup, "popup-warning").is_some());
    press(&popup, SharedString::from(Key::Control));
    find(&popup, "popup-clear")
        .expect("clear")
        .invoke_accessible_default_action();
    settle();
    assert_eq!(take(&events), [PopupEvent::ClearCollection]);
    popup.set_collected(0);
    settle();
    assert!(find(&popup, "popup-clear").is_none());
}

#[test]
fn typing_in_history_filters_and_digits_do_not_paste() {
    let (popup, events) = in_history(HistoryState::Items(vec![
        item("a", "version 1"),
        item("b", "bravo"),
    ]));
    press(&popup, "1");
    assert_eq!(popup.shared.component().get_filter(), "1");
    assert_eq!(popup.shared.component().get_rows().row_count(), 1);
    assert_eq!(take(&events), []);
    press(&popup, Key::Escape);
    assert_eq!(popup.shared.component().get_rows().row_count(), 2);
    assert_eq!(take(&events), []);
}

#[test]
fn right_expands_only_from_the_end_of_the_filter() {
    let (popup, events) = in_history(two_items());
    press(&popup, "a");
    press(&popup, Key::LeftArrow);
    press(&popup, Key::RightArrow);
    // that one only moved the caret back to the end
    assert_eq!(take(&events), []);
    press(&popup, Key::RightArrow);
    let copied = PreviewTarget::Item {
        id: "a".into(),
        format: None,
    };
    assert_eq!(
        take(&events),
        [
            PopupEvent::ItemOpened("a".into()),
            PopupEvent::PreviewWanted(copied)
        ]
    );
    popup.set_item_formats("a", vec![Format::PlainText]);
    settle();
    assert!(find(&popup, "popup-format-plain-text").is_some());
    assert!(find(&popup, "popup-format-as-copied").is_none());
    press(&popup, Key::LeftArrow);
    assert!(find(&popup, "popup-format-plain-text").is_none());
    assert_eq!(popup.shared.component().get_filter(), "a");
}

fn expanded_state(popup: &Popup, id: &str) -> (Option<bool>, Option<bool>) {
    let row = find(popup, id).expect("row");
    (row.accessible_expandable(), row.accessible_expanded())
}

#[test]
fn format_captions_show_only_while_the_digits_paste() {
    let (popup, _) = in_history(two_items());
    press(&popup, Key::RightArrow);
    popup.set_item_formats("a", vec![Format::PlainText]);
    settle();
    let caption = |popup: &Popup| {
        let rows = popup.shared.component().get_rows();
        rows.row_data(1).expect("format row").digit
    };
    assert_eq!(caption(&popup), 1);
    press(&popup, Key::UpArrow);
    assert_eq!(caption(&popup), 0);
}

#[test]
fn every_item_has_a_chevron_that_toggles() {
    let (popup, events) = in_history(two_items());
    assert!(find(&popup, "popup-history-0-formats").is_some());
    assert!(find(&popup, "popup-preview").is_none());
    let chevron = |popup: &Popup| {
        find(popup, "popup-history-1-formats")
            .expect("chevron")
            .invoke_accessible_default_action();
        settle();
    };
    chevron(&popup);
    assert!(matches!(take(&events)[..], [PopupEvent::ItemOpened(_), ..]));
    popup.set_item_formats("b", vec![Format::PlainText, Format::Json]);
    settle();
    assert_eq!(
        expanded_state(&popup, "popup-history-1"),
        (Some(true), Some(true))
    );
    assert_eq!(
        expanded_state(&popup, "popup-history-0"),
        (Some(true), Some(false))
    );
    // formats do not count as history rows
    assert!(find(&popup, "popup-history-2").is_none());
    assert!(find(&popup, "popup-format-json").is_some());
    assert!(find(&popup, "popup-preview").is_some());
    chevron(&popup);
    assert_eq!(
        expanded_state(&popup, "popup-history-1"),
        (Some(true), Some(false))
    );
    assert!(find(&popup, "popup-format-json").is_none());
}

#[test]
fn an_item_without_formats_says_so() {
    let (popup, _) = in_history(two_items());
    press(&popup, Key::RightArrow);
    popup.set_item_formats("a", Vec::new());
    settle();
    let quiet = find(&popup, "popup-no-formats").expect("row");
    assert_eq!(
        quiet.accessible_label().as_deref(),
        Some("No other formats")
    );
    assert_eq!(quiet.accessible_item_selectable(), Some(false));
}

/// Whether the row lies wholly inside the list.
fn in_view(popup: &Popup, id: &str) -> bool {
    let list = ElementQuery::from_root(popup.shared.component())
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|l| l == "Clipboard history")
        })
        .find_first()
        .expect("list");
    let row = find(popup, id).expect("row");
    let (top, row_top) = (list.absolute_position().y, row.absolute_position().y);
    row_top >= top && row_top + row.size().height <= top + list.size().height
}

#[test]
fn the_selected_row_and_the_expanded_block_scroll_into_view() {
    let many = (0..25).map(|n| item(&n.to_string(), "text")).collect();
    let (popup, _) = in_history(HistoryState::Items(many));
    for _ in 0..12 {
        press(&popup, Key::DownArrow);
    }
    assert!(in_view(&popup, "popup-history-12"));
    press(&popup, Key::RightArrow);
    popup.set_item_formats("12", vec![Format::PlainText, Format::Json]);
    settle();
    assert!(in_view(&popup, "popup-history-12"));
    assert!(in_view(&popup, "popup-format-json"));
    press(&popup, Key::DownArrow);
    press(&popup, Key::DownArrow);
    press(&popup, Key::DownArrow);
    assert!(in_view(&popup, "popup-history-13"));
    press(&popup, Key::UpArrow);
    assert!(in_view(&popup, "popup-format-json"));
}

#[test]
fn the_footer_names_the_keys_of_the_selected_row() {
    let (popup, _) = in_history(two_items());
    assert_eq!(
        footer(&popup),
        ["Enter paste as copied", "\u{2192} formats", "Esc close"]
    );
    press(&popup, Key::RightArrow);
    popup.set_item_formats("a", vec![Format::PlainText]);
    settle();
    assert_eq!(
        footer(&popup),
        ["Enter paste as copied", "\u{2190} collapse", "Esc close"]
    );
    press(&popup, Key::RightArrow);
    assert_eq!(
        footer(&popup),
        ["Enter paste", "\u{2190} collapse", "Esc close"]
    );
    press(&popup, Key::LeftArrow);
    press(&popup, "z");
    assert_eq!(footer(&popup), ["Tab current", "Esc close"]);
    popup.set_history(HistoryState::Off);
    settle();
    assert_eq!(
        footer(&popup),
        ["Enter open settings", "Tab current", "Esc close"]
    );
    press(&popup, Key::Tab);
    assert_eq!(footer(&popup), ["Enter paste", "Tab history", "Esc close"]);
}

#[test]
fn history_shows_the_warning_and_the_collection() {
    let (popup, events) = open(Current {
        cannot_restore: true,
        ..current()
    });
    take(&events);
    assert!(find(&popup, "popup-warning").is_some());
    assert!(find(&popup, "popup-clear").is_none());
    popup.set_collected(2);
    settle();
    assert!(find(&popup, "popup-collected").is_some());
    find(&popup, "popup-clear")
        .expect("clear")
        .invoke_accessible_default_action();
    settle();
    assert_eq!(take(&events), [PopupEvent::ClearCollection]);
}

/// Opens, acts before the history is there, then learns that it is off.
fn stays_after(act: impl FnOnce(&Popup)) {
    let popup = history_off_after(|popup| {
        act(popup);
        settle();
    });
    assert!(find(&popup, "popup-open-settings").is_some());
}

fn activate(popup: &Popup, id: &str) {
    find(popup, id)
        .expect("element")
        .invoke_accessible_default_action();
}

#[test]
fn a_click_on_a_tab_holds_the_view() {
    stays_after(|popup| activate(popup, "popup-tab-history"));
}

#[test]
fn a_click_on_a_chevron_holds_the_view() {
    // there is no chevron before the first reading, so its callback stands for the click
    stays_after(|popup| popup.shared.component().invoke_chevron_clicked(0));
}

#[test]
fn a_click_on_clear_holds_the_view() {
    stays_after(|popup| {
        popup.set_collected(2);
        settle();
        activate(popup, "popup-clear");
    });
}

/// The labels the footer really shows.
fn footer(popup: &Popup) -> Vec<String> {
    let footer = find(popup, "popup-hints").expect("footer");
    let texts = footer
        .query_descendants()
        .match_type_name("Text")
        .find_all();
    texts
        .iter()
        .filter_map(|e| e.accessible_label().map(|l| l.to_string()))
        .collect()
}

/// Opens, does `first`, then learns that the history is off.
fn history_off_after(first: impl FnOnce(&Popup)) -> Popup {
    let (popup, _) = open(current());
    first(&popup);
    popup.set_history(HistoryState::Off);
    settle();
    popup
}

#[test]
fn a_history_that_is_off_gives_way_to_current() {
    let popup = history_off_after(|_| {});
    assert!(find(&popup, "popup-format-plain-text").is_some());
}

#[test]
fn a_modifier_alone_does_not_hold_the_view() {
    let popup = history_off_after(|popup| press(popup, Key::Control));
    assert!(find(&popup, "popup-format-plain-text").is_some());
}

#[test]
fn a_typed_key_holds_the_view() {
    let popup = history_off_after(|popup| press(popup, "x"));
    assert!(find(&popup, "popup-open-settings").is_some());
}

#[test]
fn reading_is_said_only_when_it_is_slow() {
    let (popup, _) = in_current(current());
    press_without_waiting(&popup, Key::Tab);
    assert_eq!(popup.shared.component().get_message(), "");
    settle();
    assert_eq!(
        popup.shared.component().get_message(),
        "Reading clipboard history..."
    );
}

fn press_without_waiting(popup: &Popup, key: Key) {
    let window = popup.shared.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
}

#[test]
fn history_states_have_their_texts() {
    let (popup, events) = in_history(two_items());
    popup.set_history(HistoryState::Off);
    settle();
    take(&events);
    let message = |popup: &Popup| popup.shared.component().get_message();
    assert_eq!(message(&popup), "Clipboard history is off in Windows.");
    assert!(find(&popup, "popup-open-settings").is_some());
    press(&popup, Key::Return);
    assert_eq!(take(&events), [PopupEvent::OpenClipboardSettings]);
    popup.set_history(HistoryState::Unreadable);
    settle();
    assert_eq!(message(&popup), "Can't read clipboard history.");
    popup.set_history(HistoryState::Items(Vec::new()));
    settle();
    assert_eq!(message(&popup), "Clipboard history is empty.");
    popup.set_history(two_items());
    press(&popup, "z");
    assert_eq!(message(&popup), "No items match \u{201c}z\u{201d}.");
}

#[test]
fn a_removed_item_shows_the_notice_line() {
    let (popup, _) = in_history(two_items());
    popup.item_removed("a");
    settle();
    assert!(find(&popup, "popup-note").is_some());
    assert_eq!(popup.shared.component().get_rows().row_count(), 1);
}

#[test]
fn a_paste_after_a_removed_item_works() {
    let (popup, events) = in_history(two_items());
    press(&popup, Key::Return);
    assert!(matches!(take(&events)[..], [.., PopupEvent::Paste(_)]));
    popup.item_removed("a");
    settle();
    press(&popup, Key::Return);
    assert!(matches!(take(&events)[..], [.., PopupEvent::Paste(_)]));
}

#[test]
fn the_filter_searches_past_what_a_row_shows() {
    let long = format!("{}needle", "hay ".repeat(100));
    let (popup, events) = in_history(HistoryState::Items(vec![item("a", &long)]));
    for letter in "needle".chars() {
        press(&popup, letter.to_string());
    }
    take(&events);
    press(&popup, Key::Return);
    assert!(matches!(take(&events)[..], [PopupEvent::Paste(_)]));
}

#[test]
fn a_panic_in_a_callback_closes_the_popup() {
    i_slint_backend_testing::init_no_event_loop();
    let events = Events::default();
    let seen = events.clone();
    let popup = Popup::build(current(), &appearance(), move |e| {
        assert!(!matches!(e, PopupEvent::Paste(_)), "boom");
        seen.borrow_mut().push(e);
    })
    .expect("popup");
    popup.shared.window().show().expect("show");
    popup.shared.grab_focus();
    settle();
    press(&popup, Key::Tab);
    press(&popup, Key::Return);
    assert!(
        take(&events)
            .iter()
            .any(|e| matches!(e, PopupEvent::Closed(CloseReason::NoFocus)))
    );
}

#[path = "tests/scroll.rs"]
mod scroll;

slint::slint! {
    #[edition = "1.19"]
    export component ModifierProbe inherits Window {
        out property <bool> control;
        forward-focus: scope;
        scope := FocusScope {
            key-pressed(event) => {
                root.control = event.modifiers.control;
                accept
            }
        }
    }
}

/// Whether the next window still sees Control as held.
fn control_is_left_over() -> bool {
    let probe = ModifierProbe::new().expect("probe");
    probe.show().expect("show");
    let text = SharedString::from("a");
    probe
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text });
    probe.get_control()
}

/// Holds Control down in a popup that then goes away.
fn leaves_no_modifier_down(go_away: impl FnOnce(Popup)) {
    let (popup, _events) = open(current());
    let text = SharedString::from(Key::Control);
    popup
        .shared
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text });
    go_away(popup);
    assert!(!control_is_left_over());
}

#[test]
fn a_closed_popup_leaves_no_modifier_down() {
    leaves_no_modifier_down(|popup| popup.shared.close(CloseReason::FocusLost));
}

#[test]
fn a_dropped_popup_leaves_no_modifier_down() {
    leaves_no_modifier_down(drop);
}
