//! Screenshots of the Converter window and its settings page from the real app, light and
//! dark, at the default and at the minimum size. They go to the evidence folder.

use std::fs;

use e2e::{App, Desk, Window, evidence_dir, wait_until};
use tt_win::test_support::{min_track_size, screenshot};
use tt_win::window_style::window_rect;
use winsafe::{self as w, co};

use crate::color_picker_support::keep_clipboard;
use crate::common::{VK_ESCAPE, go_to, wait_value};
use crate::converter_support::*;

/// Resizes to the window's own minimum size. It is asked for, not left to `SetWindowPos`:
/// winit windows take a smaller size from there than a user can drag them to.
pub(crate) fn shrink(window: &Window) {
    let handle = window.handle();
    let before = window_rect(handle).expect("window rect");
    let (width, height) = min_track_size(handle).expect("the window names no minimum size");
    let _ = w::EnumWindows(|found| {
        if found.ptr() as isize != handle {
            return true;
        }
        let flags = co::SWP::NOZORDER | co::SWP::NOACTIVATE;
        let resized = found.SetWindowPos(
            w::HwndPlace::None,
            w::POINT::with(before.x, before.y),
            w::SIZE::with(width, height),
            flags,
        );
        resized.expect("resized");
        false
    });
    wait_until("the window at its minimum size", || {
        window_rect(handle).is_ok_and(|now| (now.width, now.height) == (width, height))
    });
}

pub(crate) fn shoot(window: &Window, name: &str) {
    let folder = evidence_dir();
    fs::create_dir_all(&folder).expect("evidence folder");
    // a resize or a theme change is drawn a frame later
    crate::advanced_copy::let_pass(std::time::Duration::from_millis(500));
    screenshot(window.handle(), &folder.join(format!("{name}.png"))).expect("screenshot");
}

#[test]
#[ignore = "uses the real desktop"]
fn cv_gallery() {
    let Some(desk) = Desk::acquire("CV-gallery") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    for theme in ["light", "dark"] {
        let text = settings("") + &format!("\n[general]\ntheme = \"{theme}\"\n");
        let app = App::launch("CV-gallery", &text);
        let Some(window) = open_from_tray(&desk, &app) else {
            return;
        };
        wait_focus(&window, "unit-query");
        window.type_text(&desk, "5 ft 3 in");
        wait_value(&window, "unit-from", "ft + in");
        shoot(&window, &format!("converter-units-{theme}"));
        shrink(&window);
        shoot(&window, &format!("converter-units-{theme}-min"));
        window.press(&desk, tt_win::input::Modifiers::NONE, VK_ESCAPE);
        wait_closed(&app);

        let page = app.open_settings();
        page.activate(&desk);
        go_to(&desk, &page, "nav-converter", "open-converter");
        shoot(&page, &format!("converter-page-{theme}"));
        shrink(&page);
        shoot(&page, &format!("converter-page-{theme}-min"));
    }
}
