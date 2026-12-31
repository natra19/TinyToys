use tt_core::ModuleId;
use tt_core::quick_access::{Board, Direction, Item, ItemRef, Target, pinned_group};

use super::*;

/// Seven apps in one group: six in the first row, one in the second.
fn board() -> Board {
    let mut group = pinned_group();
    group.items = (0..7)
        .map(|i| Item::new(Target::App(format!("a{i}")), Some(format!("App {i}"))))
        .collect();
    let mut board = Board::default();
    board.groups.push(group);
    board
}

fn state() -> State {
    let tools = ModuleId::ALL
        .iter()
        .map(|module| (*module, ToolState::On))
        .collect();
    State::new(board(), tools, true, |_| None)
}

#[test]
fn up_from_the_top_row_asks_for_the_filter() {
    let mut state = state();
    assert!(state.step(Direction::Up));
    assert!(!state.step(Direction::Down));
    assert_eq!(state.selected, Some(Sel::pin(ItemRef::new(0, 6))));
    assert!(!state.step(Direction::Up));
    assert_eq!(state.selected, Some(Sel::pin(ItemRef::new(0, 0))));
}

#[test]
fn right_from_the_last_column_reaches_the_rail_and_left_comes_back() {
    let mut state = state();
    for _ in 0..5 {
        state.step(Direction::Right);
    }
    assert_eq!(
        (state.selected.clone(), state.rail),
        (Some(Sel::pin(ItemRef::new(0, 5))), None)
    );
    state.step(Direction::Right);
    assert_eq!(state.selected, None);
    let first = state.rail.expect("in the rail");
    state.step(Direction::Down);
    assert_eq!(state.rail, Some(first + 1));
    state.step(Direction::Left);
    assert!(state.rail.is_none() && state.selected.is_some());
}

#[test]
fn down_from_the_last_row_stays_on_the_board() {
    let mut state = state();
    state.step(Direction::Down);
    state.step(Direction::Down);
    assert_eq!(
        (state.selected.clone(), state.rail),
        (Some(Sel::pin(ItemRef::new(0, 6))), None)
    );
}

#[test]
fn the_filter_takes_the_users_items_before_the_rail() {
    let mut state = state();
    state.set_query("p");
    assert_eq!(state.selected, Some(Sel::pin(ItemRef::new(0, 0))));
    assert!(state.rail.is_none());
    assert!(!state.rail_entries().is_empty());
    state.set_query("conv");
    assert_eq!((state.selected.clone(), state.rail), (None, Some(3)));
    // every entry keeps its place; only the found one is a stop
    assert_eq!(state.rail_entries().len(), 6);
    assert_eq!(state.rail_stops(), [3]);
}

#[test]
fn the_rail_shows_only_the_tools_that_are_on_and_can_be_hidden() {
    let mut state = state();
    assert_eq!(state.rail_entries().len(), 6);
    state.tools.insert(ModuleId::Converter, ToolState::Off);
    assert_eq!(state.rail_entries().len(), 5);
    state.show_tools = false;
    state.set_query("note");
    assert!(state.rail_entries().is_empty() && state.rail.is_none());
}

#[test]
fn the_picker_leaves_out_the_actions_of_tools_that_are_not_in_the_build() {
    let absent = [ModuleId::ScreenCapture, ModuleId::HttpClient];
    let mut state = state();
    for module in absent {
        state.tools.insert(module, ToolState::Absent);
    }
    let picker = state.new_picker(Some(0), None);
    let offered: Vec<_> = picker
        .entries()
        .iter()
        .map(|entry| entry.name().to_owned())
        .collect();
    assert!(offered.iter().any(|name| name == "Pick a color"));
    assert!(!offered.iter().any(|name| name == "Capture screen"));
    assert!(!offered.iter().any(|name| name == "HTTP Client"));
}
