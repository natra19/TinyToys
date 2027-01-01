use windows::Win32::Foundation::COLORREF;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetLayeredWindowAttributes, GetWindowLongPtrW, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
    SetWindowLongPtrW, WS_EX_APPWINDOW,
};

use super::{KEPT, OverlayStyle, alpha};
use crate::handle::hwnd;
use crate::system_window::SystemWindow;

fn layered_alpha(window: isize) -> Option<u8> {
    let (mut key, mut alpha, mut flags) = (COLORREF(0), 0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    // SAFETY: valid out pointers on a window owned by this test.
    unsafe {
        GetLayeredWindowAttributes(
            hwnd(window),
            Some(&mut key),
            Some(&mut alpha),
            Some(&mut flags),
        )
    }
    .ok()
    .map(|()| alpha)
}

#[test]
fn opacity_maps_to_the_window_alpha() {
    assert_eq!(alpha(100), 255);
    assert_eq!(alpha(85), 217);
    assert_eq!(alpha(70), 179);
    assert_eq!(alpha(200), 255);
}

#[test]
fn overlay_style_keeps_flags_and_switches_between_per_pixel_and_uniform_alpha() {
    let window = SystemWindow::new("tt-test-overlay-style", |_| {}).expect("hidden window");
    let id = window.id();
    let mut style = OverlayStyle::apply(id, 85, true).expect("apply");
    let expected_alpha = if style.per_pixel() { 255 } else { alpha(85) };
    assert_eq!(layered_alpha(id), Some(expected_alpha));

    // Rewriting extended styles as winit does must preserve all overlay bits.
    // SAFETY: hidden test window owned by this thread.
    unsafe { SetWindowLongPtrW(hwnd(id), GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize) };
    // SAFETY: querying extended styles of our own test window.
    let actual = unsafe { GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) } as u32;
    assert_eq!(actual & KEPT, KEPT);
    assert_eq!(actual & WS_EX_APPWINDOW.0, 0);

    // Switching to uniform alpha updates LWA_ALPHA to the requested percent.
    let per_pixel = style.set_surface(false, 70).expect("uniform");
    assert!(!per_pixel);
    assert_eq!(layered_alpha(id), Some(alpha(70)));
    style.set_opacity(90).expect("opacity");
    assert_eq!(layered_alpha(id), Some(alpha(90)));
}
