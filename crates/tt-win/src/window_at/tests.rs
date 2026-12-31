use super::*;

#[test]
fn no_window_is_nothing() {
    assert_eq!(picked(HWND::default()), Picked::Nothing);
}
