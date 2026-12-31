use super::*;

#[test]
fn each_hotkey_opens_the_switcher_its_way() {
    assert_eq!(open_of(Press::Forward), Open::Forward);
    assert_eq!(open_of(Press::Back), Open::Backward);
    assert_eq!(open_of(Press::Pin), Open::Pinned);
}

#[test]
fn the_popups_window_is_taken_over_once_and_only_while_it_was_open() {
    let origin = PopupOrigin::default();
    assert_eq!(origin.taken(false), None);

    origin.opening(Some(7));
    assert_eq!(origin.taken(true), Some(7));
    assert_eq!(origin.taken(true), None);

    // closed by itself before the switcher came
    origin.opening(Some(7));
    assert_eq!(origin.taken(false), None);

    origin.opening(Some(7));
    origin.opening(Some(9));
    assert_eq!(origin.taken(true), Some(9));
}
