use super::super::CloseReason;
use super::super::{HistoryRow, HistoryState, RowKind};
use super::*;
use tt_core::convert::Format;

fn current() -> Current {
    Current {
        source: "HTML text, 12 characters".into(),
        formats: vec![Format::PlainText, Format::Markdown, Format::Json],
        private: false,
        cannot_restore: false,
        message: None,
        collected: 0,
    }
}

fn item(id: &str, kind: RowKind, preview: &str) -> HistoryRow {
    HistoryRow {
        id: id.into(),
        kind,
        preview: preview.into(),
        time: "Now".into(),
        thumbnail: None,
    }
}

fn items() -> HistoryState {
    HistoryState::Items(vec![
        item("a", RowKind::Text, "first\r\n  second"),
        item("b", RowKind::Image, "Image, 2 x 2"),
        item("c", RowKind::Html, "Đà Nẵng 2"),
    ])
}

fn in_current() -> State {
    let mut state = State::new(current());
    state.key(Key::Tab);
    state
}

fn in_history() -> State {
    let mut state = State::new(current());
    state.set_history(items());
    state
}

fn pasted(events: Option<Vec<PopupEvent>>) -> (String, Option<Format>) {
    match events.as_deref() {
        Some([PopupEvent::Paste(PreviewTarget::Item { id, format })]) => (id.clone(), *format),
        other => panic!("no item pasted: {other:?}"),
    }
}

#[test]
fn arrows_wrap_and_digits_paste_in_current() {
    let mut state = in_current();
    state.key(Key::Up);
    assert_eq!(state.selected(), 2);
    state.key(Key::Down);
    assert_eq!(state.selected(), 0);
    let second = PreviewTarget::Current(Format::Markdown);
    assert_eq!(
        state.key(Key::Digit(2)),
        Some(vec![PopupEvent::Paste(second)])
    );
    assert_eq!(state.key(Key::Digit(4)), Some(vec![]));
}

#[test]
fn a_message_replaces_the_list_and_nothing_can_be_pasted() {
    let mut state = State::new(Current {
        message: Some("Clipboard is empty.".into()),
        ..current()
    });
    state.key(Key::Tab);
    assert_eq!(state.row_count(), 0);
    assert_eq!(state.key(Key::Enter), Some(vec![]));
    assert_eq!(state.sync_preview(), None);
}

#[test]
fn the_preview_is_asked_for_once_and_stale_answers_are_dropped() {
    let mut state = in_current();
    let first = PreviewTarget::Current(Format::PlainText);
    assert_eq!(
        state.sync_preview(),
        Some(PopupEvent::PreviewWanted(first.clone()))
    );
    assert_eq!(state.sync_preview(), None);
    state.key(Key::Down);
    state.sync_preview();
    state.set_preview(&first, Ok("old".into()));
    assert_eq!(state.preview, None);
    state.set_preview(&PreviewTarget::Current(Format::Markdown), Ok("new".into()));
    assert_eq!(state.preview, Some(Ok("new".into())));
}

#[test]
fn private_content_has_no_preview_request() {
    let mut state = State::new(Current {
        private: true,
        ..current()
    });
    assert_eq!(state.sync_preview(), None);
}

#[test]
fn it_opens_on_history_and_reads_it_once_focused() {
    let mut state = State::new(current());
    assert_eq!(state.view, View::History);
    assert_eq!(state.sync_preview(), None);
    assert_eq!(state.focused(), [PopupEvent::HistoryOpened]);
}

#[test]
fn private_content_opens_on_current() {
    let mut state = State::new(Current {
        private: true,
        ..current()
    });
    assert_eq!(state.view, View::Current);
    assert_eq!(state.focused(), []);
}

#[test]
fn tab_reads_the_history_and_comes_back_to_the_first_format() {
    let mut state = in_current();
    state.key(Key::Down);
    assert_eq!(state.key(Key::Tab), Some(vec![PopupEvent::HistoryOpened]));
    assert_eq!(state.view, View::History);
    state.key(Key::Tab);
    assert_eq!((state.view, state.selected()), (View::Current, 0));
}

fn nothing_to_show() -> [HistoryState; 3] {
    [
        HistoryState::Off,
        HistoryState::Unreadable,
        HistoryState::Items(Vec::new()),
    ]
}

#[test]
fn a_first_reading_with_nothing_to_show_goes_to_current() {
    for history in nothing_to_show() {
        let mut state = State::new(current());
        state.set_history(HistoryState::Loading);
        assert_eq!(state.view, View::History);
        state.set_history(history);
        assert_eq!(state.view, View::Current);
        assert_eq!(state.key(Key::Tab), Some(vec![PopupEvent::HistoryOpened]));
        assert_eq!(state.view, View::History);
    }
}

#[test]
fn the_view_stays_once_the_user_did_something() {
    for history in nothing_to_show() {
        let mut state = State::new(current());
        state.touch();
        state.set_history(history);
        assert_eq!(state.view, View::History);
    }
}

#[test]
fn only_the_first_reading_changes_the_view() {
    let mut state = in_history();
    state.set_history(HistoryState::Off);
    assert_eq!(state.view, View::History);
}

#[test]
fn rows_are_one_line() {
    let state = in_history();
    assert_eq!(state.matches()[0].preview, "first second");
}

#[test]
fn filtering_ignores_case_and_diacritics_and_hides_images() {
    let mut state = in_history();
    state.filter_changed("da nang");
    let ids: Vec<&str> = state.matches().iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["c"]);
    assert_eq!(pasted(state.key(Key::Enter)), ("c".into(), None));
}

#[test]
fn history_leaves_typing_keys_to_the_filter() {
    let mut state = in_history();
    for key in [
        Key::Digit(1),
        Key::Left,
        Key::ClearShortcut,
        Key::Right {
            caret_at_end: false,
        },
    ] {
        assert_eq!(state.key(key), None, "{key:?}");
    }
}

#[test]
fn escape_clears_the_filter_before_it_closes() {
    let mut state = in_history();
    state.filter_changed("x");
    assert_eq!(state.key(Key::Escape), Some(vec![]));
    assert_eq!(state.filter, "");
    assert_eq!(
        state.key(Key::Escape),
        Some(vec![PopupEvent::Closed(CloseReason::Escape)])
    );
}

fn right(state: &mut State) -> Option<Vec<PopupEvent>> {
    state.key(Key::Right { caret_at_end: true })
}

/// The second match of the filter "n" (item "c"), expanded with two formats.
fn expanded() -> State {
    let mut state = in_history();
    state.filter_changed("n");
    state.key(Key::Down);
    right(&mut state);
    state.set_item_formats("c", vec![Format::PlainText, Format::Markdown]);
    state
}

#[test]
fn right_expands_in_place_and_then_selects_the_first_format() {
    let mut state = in_history();
    assert_eq!(
        right(&mut state),
        Some(vec![PopupEvent::ItemOpened("a".into())])
    );
    // nothing below the item until the formats are known
    assert_eq!(right(&mut state), Some(vec![]));
    assert_eq!((state.row_count(), state.selected()), (3, 0));
    state.set_item_formats("a", vec![Format::PlainText, Format::Json]);
    assert_eq!((state.view, state.row_count()), (View::History, 5));
    assert_eq!(right(&mut state), Some(vec![]));
    assert_eq!(state.selected(), 1);
    assert_eq!(
        pasted(state.key(Key::Enter)),
        ("a".into(), Some(Format::PlainText))
    );
}

#[test]
fn arrows_and_enter_go_through_items_and_formats() {
    let mut state = expanded();
    assert_eq!(state.selected(), 1);
    assert_eq!(pasted(state.key(Key::Enter)), ("c".into(), None));
    state.key(Key::Down);
    state.key(Key::Down);
    assert_eq!(
        pasted(state.key(Key::Enter)),
        ("c".into(), Some(Format::Markdown))
    );
    state.key(Key::Down);
    assert_eq!(state.selected(), 0);
    state.key(Key::Up);
    assert_eq!(state.selected(), 3);
}

#[test]
fn digits_paste_a_format_on_the_expanded_item_and_its_formats() {
    let mut state = expanded();
    let markdown = ("c".into(), Some(Format::Markdown));
    assert_eq!(pasted(state.key(Key::Digit(2))), markdown);
    state.key(Key::Down);
    assert_eq!(pasted(state.key(Key::Digit(2))), markdown);
    assert_eq!(state.key(Key::Digit(3)), Some(vec![]));
    state.key(Key::Left);
    assert_eq!(state.key(Key::Digit(2)), None);
}

#[test]
fn digits_are_typed_when_another_item_is_selected() {
    let mut state = expanded();
    state.key(Key::Up);
    assert_eq!(state.key(Key::Digit(2)), None);
    // leaving the item does not collapse it
    assert_eq!(state.expanded_at(), Some(1));
}

#[test]
fn loading_while_the_list_is_there_keeps_selection_and_expansion() {
    let mut state = in_history();
    state.key(Key::Tab);
    state.key(Key::Tab);
    state.key(Key::Down);
    state.key(Key::Down);
    right(&mut state);
    state.set_history(HistoryState::Loading);
    state.set_history(items());
    assert_eq!((state.expanded_at(), state.selected()), (Some(2), 2));
    assert_eq!(pasted(state.key(Key::Enter)), ("c".into(), None));
}

#[test]
fn left_collapses_and_selects_the_item() {
    let mut state = expanded();
    state.key(Key::Down);
    assert_eq!(state.key(Key::Left), Some(vec![]));
    assert_eq!(
        (state.row_count(), state.selected(), state.filter.as_str()),
        (2, 1, "n")
    );
    assert_eq!(state.key(Key::Left), None);
}

#[test]
fn at_most_one_item_is_expanded() {
    let mut state = expanded();
    state.key(Key::Up);
    assert_eq!(state.selected(), 0);
    assert_eq!(
        right(&mut state),
        Some(vec![PopupEvent::ItemOpened("a".into())])
    );
    assert_eq!((state.row_count(), state.selected()), (2, 0));
}

#[test]
fn the_chevron_toggles() {
    let mut state = in_history();
    assert_eq!(state.toggle(2), [PopupEvent::ItemOpened("c".into())]);
    assert_eq!((state.expanded_at(), state.selected()), (Some(2), 2));
    assert_eq!(state.toggle(2), []);
    assert_eq!((state.expanded_at(), state.selected()), (None, 2));
}

#[test]
fn typing_and_leaving_the_view_collapse() {
    let mut state = expanded();
    state.filter_changed("");
    assert_eq!((state.row_count(), state.selected()), (3, 0));
    let mut state = expanded();
    state.key(Key::Tab);
    state.key(Key::Tab);
    assert_eq!(state.expanded_at(), None);
}

#[test]
fn the_quiet_row_is_skipped_and_cannot_be_pasted() {
    let mut state = in_history();
    right(&mut state);
    state.set_item_formats("a", Vec::new());
    assert_eq!(state.row_count(), 4);
    assert_eq!(state.paste(1), []);
    assert_eq!(state.key(Key::Digit(1)), Some(vec![]));
    assert_eq!(right(&mut state), Some(vec![]));
    assert_eq!(state.selected(), 0);
    state.key(Key::Down);
    assert_eq!(state.selected(), 2);
    state.key(Key::Up);
    assert_eq!(state.selected(), 0);
}

#[test]
fn the_preview_follows_the_selection_only_while_expanded() {
    let mut state = in_history();
    state.key(Key::Down);
    assert_eq!(state.sync_preview(), None);
    state.key(Key::Up);
    right(&mut state);
    let copied = PreviewTarget::Item {
        id: "a".into(),
        format: None,
    };
    assert_eq!(
        state.sync_preview(),
        Some(PopupEvent::PreviewWanted(copied.clone()))
    );
    state.key(Key::Left);
    assert_eq!(state.sync_preview(), None);
    state.set_preview(&copied, Ok("late".into()));
    assert_eq!(state.preview, None);
}

#[test]
fn formats_of_a_collapsed_item_are_ignored() {
    let mut state = in_history();
    right(&mut state);
    state.key(Key::Left);
    state.set_item_formats("a", vec![Format::Json]);
    assert_eq!(state.row_count(), 3);
}

#[test]
fn late_formats_do_not_move_the_selection() {
    let mut state = in_history();
    right(&mut state);
    state.key(Key::Down);
    state.set_item_formats("a", vec![Format::PlainText, Format::Json]);
    assert_eq!(state.selected(), 3);
    assert_eq!(pasted(state.key(Key::Enter)), ("b".into(), None));
}

#[test]
fn a_removed_item_leaves_the_list_with_its_formats() {
    let mut state = expanded();
    state.filter_changed("");
    state.toggle(2);
    state.set_item_formats("c", vec![Format::Json]);
    state.key(Key::Down);
    state.item_removed("c");
    assert_eq!((state.expanded_at(), state.row_count()), (None, 2));
    assert!(state.note);
    assert_eq!(state.selected(), 1);
}

#[test]
fn removing_another_item_keeps_the_expanded_one_and_the_selection() {
    let mut state = in_history();
    state.toggle(2);
    state.set_item_formats("c", vec![Format::Json]);
    state.key(Key::Down);
    state.item_removed("a");
    assert_eq!((state.expanded_at(), state.selected()), (Some(1), 2));
}

#[test]
fn a_new_reading_keeps_the_selected_item() {
    let mut state = in_history();
    state.key(Key::Down);
    state.set_history(HistoryState::Items(vec![
        item("new", RowKind::Text, "n"),
        item("a", RowKind::Text, "a"),
        item("b", RowKind::Image, "i"),
    ]));
    assert_eq!(state.selected(), 2);
}

#[test]
fn enter_opens_the_settings_when_the_history_is_off() {
    let mut state = in_history();
    state.set_history(HistoryState::Off);
    assert!(!state.has_filter());
    assert_eq!(
        state.key(Key::Enter),
        Some(vec![PopupEvent::OpenClipboardSettings])
    );
}

#[test]
fn clear_needs_a_collection() {
    let mut state = in_current();
    assert_eq!(state.key(Key::ClearShortcut), Some(vec![]));
    state.set_collected(2);
    assert_eq!(
        state.key(Key::ClearShortcut),
        Some(vec![PopupEvent::ClearCollection])
    );
}

#[test]
fn history_clears_the_collection_only_by_its_button() {
    let mut state = in_history();
    state.set_collected(2);
    assert_eq!(state.key(Key::ClearShortcut), None);
    assert_eq!(state.clear_collection(), [PopupEvent::ClearCollection]);
}

/// The ways reading one item can fail.
fn failures() -> [Option<HistoryState>; 3] {
    [
        None,
        Some(HistoryState::Off),
        Some(HistoryState::Unreadable),
    ]
}

#[test]
fn a_late_failure_of_a_collapsed_item_is_dropped() {
    for failure in failures() {
        let mut state = in_history();
        right(&mut state);
        state.key(Key::Left);
        state.item_failed("a", failure);
        assert_eq!((state.row_count(), state.note), (3, false));
        assert!(matches!(state.history, History::Ready(_)));
    }
}

#[test]
fn a_failure_of_the_expanded_item_shows() {
    let [removed, off, unreadable] = failures().map(|failure| {
        let mut state = in_history();
        right(&mut state);
        state.item_failed("a", failure);
        state
    });
    assert_eq!((removed.row_count(), removed.note), (2, true));
    assert!(matches!(off.history, History::Off));
    assert!(matches!(unreadable.history, History::Unreadable));
}
