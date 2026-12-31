use super::*;
use crate::quick_access::{Group, Item, Target};

fn group(names: &[&str]) -> Group {
    let mut group = Group::new("g");
    group.items = names
        .iter()
        .map(|n| Item::new(Target::App((*n).into()), None))
        .collect();
    group
}

#[test]
fn ignores_case_and_diacritics_and_drops_groups_without_matches() {
    let board = Board {
        groups: vec![group(&[]), group(&["Máy tính", "Đường dẫn"]), group(&["x"])],
        ..Board::default()
    };
    let found = filter(&board, "DUONG");
    assert_eq!(
        found.groups,
        [FilteredGroup {
            group: 1,
            items: vec![1]
        }]
    );
    assert_eq!(found.first, Some(ItemRef::new(1, 1)));
    let all = filter(&board, "  ");
    assert_eq!(all.groups.len(), 3);
    assert_eq!(all.first, Some(ItemRef::new(1, 0)));
    assert_eq!(filter(&board, "zzz").first, None);
}
