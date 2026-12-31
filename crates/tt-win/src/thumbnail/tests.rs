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

/// DWM draws no Acrylic behind a layered window, so an opaque one must not stay layered.
#[test]
fn a_window_is_layered_only_while_it_is_see_through() {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_LAYERED};
    let window = SystemWindow::new("tt-test-alpha", |_| {}).expect("window");
    let layered = || {
        // SAFETY: a plain query.
        let style = unsafe { GetWindowLongPtrW(crate::handle::hwnd(window.id()), GWL_EXSTYLE) };
        style & WS_EX_LAYERED.0 as isize != 0
    };
    for (alpha, see_through) in [(255, false), (100, true), (255, false)] {
        set_alpha(window.id(), alpha).expect("alpha");
        assert_eq!(layered(), see_through, "alpha {alpha}");
    }
}
