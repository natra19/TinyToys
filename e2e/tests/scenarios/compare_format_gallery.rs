//! Screenshots of the Compare & Format window and its settings page from the real app, light
//! and dark, at the default and at the minimum size. They go to the evidence folder.

use e2e::{App, Desk};
use tt_win::input::Modifiers;

use crate::color_picker_support::keep_clipboard;
use crate::common::{go_to, wait_name};
use crate::compare_format_support::*;
use crate::converter_gallery::{shoot, shrink};
use crate::converter_support::{CTRL, retype};

#[test]
#[ignore = "uses the real desktop"]
fn cf_gallery() {
    let Some(desk) = Desk::acquire("CF-gallery") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    for theme in ["light", "dark"] {
        let text = settings("") + &format!("\n[general]\ntheme = \"{theme}\"\n");
        let app = App::launch("CF-gallery", &text);
        let Some(window) = open_from_tray(&desk, &app) else {
            return;
        };
        retype(
            &desk,
            &window,
            "cf-input",
            r#"{"id":1,"name":"TT-CF","ok":true}"#,
        );
        wait_name(&window, "cf-status", "Valid JSON");
        shoot(&window, &format!("compare-format-format-{theme}"));
        window.click(&desk, "cf-tab-compare");
        retype(&desk, &window, "cf-left", "TT-CF one two");
        retype(&desk, &window, "cf-right", "TT-CF one three");
        window.click(&desk, "cf-compare");
        wait_name(&window, "cf-status", "1 change");
        shoot(&window, &format!("compare-format-compare-{theme}"));
        shrink(&window);
        shoot(&window, &format!("compare-format-compare-{theme}-min"));
        window.press(&desk, Modifiers::NONE, crate::common::VK_ESCAPE);
        window.press(&desk, CTRL, KEY_W);
        wait_closed(&app);

        let page = app.open_settings();
        page.activate(&desk);
        go_to(&desk, &page, "nav-compare-format", "open-compare-format");
        shoot(&page, &format!("compare-format-page-{theme}"));
        shrink(&page);
        shoot(&page, &format!("compare-format-page-{theme}-min"));
    }
}
