use super::*;
use crate::quick_access::View;

#[test]
fn the_rail_holds_six_actions_and_imported_apps_get_a_wide_neutral_group() {
    assert_eq!(RAIL_ACTIONS.len(), 6);
    let group = pinned_group();
    assert_eq!(
        (
            group.name.as_str(),
            group.size,
            group.view,
            group.items.len()
        ),
        ("Pinned", Size::Wide, View::Tiles, 0)
    );
}

#[test]
fn ids_are_stable_and_two_run_under_another_id() {
    let other: Vec<_> = ToolAction::ALL
        .iter()
        .filter(|a| a.id() != a.module_action())
        .map(|a| (a.id(), a.module_action()))
        .collect();
    assert_eq!(
        other,
        [
            ("open-converter", "show-converter"),
            ("open-performance", "show-performance")
        ]
    );
    for action in ToolAction::ALL {
        assert_eq!(ToolAction::from_id(action.id()), Some(*action));
    }
}
