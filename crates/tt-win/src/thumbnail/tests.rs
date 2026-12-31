use super::*;
use crate::system_window::SystemWindow;

#[test]
fn a_window_that_does_not_exist_cannot_be_registered() {
    let ours = SystemWindow::new("tt-test-thumbnail-bad", |_| {}).expect("window");
    assert!(Thumbnail::register(ours.id(), 0).is_err());
    assert!(Thumbnail::register(0, ours.id()).is_err());
}

#[test]
fn registers_hides_and_drops_between_hidden_windows_of_our_own() {
    let destination = SystemWindow::new("tt-test-thumbnail-to", |_| {}).expect("window");
    let source = SystemWindow::new("tt-test-thumbnail-from", |_| {}).expect("window");
    let thumbnail = Thumbnail::register(destination.id(), source.id()).expect("thumbnail");
    let at = PixelRect {
        x: 0,
        y: 0,
        width: 10,
        height: 10,
    };
    thumbnail.show(at).expect("show");
    thumbnail.hide().expect("hide");
}

#[test]
fn a_resting_pointer_is_packed_for_a_mouse_message_only_inside_the_window() {
    use super::own_window::mouse_position;
    use windows::Win32::Foundation::{LPARAM, POINT};

    let client = RECT {
        left: 0,
        top: 0,
        right: 640,
        bottom: 300,
    };
    let at = |x, y| mouse_position(POINT { x, y }, client);
    assert_eq!(at(12, 34), Some(LPARAM(34 << 16 | 12)));
    assert_eq!(at(0, 0), Some(LPARAM(0)));
    assert_eq!(at(639, 299), Some(LPARAM(299 << 16 | 639)));
    for (x, y) in [(-1, 10), (10, -1), (640, 10), (10, 300)] {
        assert_eq!(at(x, y), None);
    }
}
