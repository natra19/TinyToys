use super::*;

fn labels(collected: usize, restorable: bool) -> Vec<String> {
    let items = tray_entries(collected, restorable);
    items.into_iter().map(|item| item.label).collect()
}

#[test]
fn the_tray_lists_only_what_applies() {
    assert!(labels(0, false).is_empty());
    assert_eq!(labels(1, false), ["Clear collection (1 item)"]);
    assert_eq!(
        labels(2, true),
        ["Clear collection (2 items)", "Restore previous clipboard"]
    );
}

#[test]
fn the_restore_entry_sends_the_restore_action() {
    let items = tray_entries(0, true);
    assert_eq!(items[0].action, RESTORE);
}
