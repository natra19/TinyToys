use super::*;
use crate::quick_access::{Board, FileState, Item, Target, load, pinned_group};

#[test]
fn an_imported_board_round_trips() {
    let mut group = pinned_group();
    group
        .items
        .push(Item::new(Target::App("a!b".into()), Some("A".into())));
    let board = Board {
        groups: vec![group],
        ..Board::default()
    };
    let written = to_toml(&board).unwrap_or_default();
    assert!(written.starts_with("version = 1"));
    assert_eq!(
        load(FileState::Content(written.as_bytes())).board,
        Some(board)
    );
}
