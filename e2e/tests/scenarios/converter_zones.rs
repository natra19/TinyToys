//! CV-03 (a time that a clock change skips) and CV-04 (places), from the spec's scenarios.
//!
//! Rows are read by their accessible names (`New York City, 22:00, ...`). Dates are typed, so
//! nothing depends on the clock or the zone of the machine.

use e2e::{App, Desk, Window, wait_until};
use tt_win::input::Modifiers;

use crate::color_picker_copy::Copies;
use crate::common::{VK_ENTER, saved, wait_name};
use crate::converter_support::*;

const NEW_YORK: &str = r#"
last_tab = "zones"
places = [
    { name = "New York City", zone = "America/New_York" },
    { name = "London", zone = "Europe/London" },
]
home = 0
"#;

const HANOI: &str = r#"
last_tab = "zones"
places = [
    { name = "Hanoi", zone = "Asia/Ho_Chi_Minh" },
    { name = "London", zone = "Europe/London" },
]
home = 0
"#;

/// Applies a date and a time of the home place.
#[track_caller]
fn set_moment(desk: &Desk, window: &Window, date: &str, time: &str) {
    retype(desk, window, "zone-date", date);
    window.press(desk, Modifiers::NONE, VK_ENTER);
    retype(desk, window, "zone-time", time);
    window.press(desk, Modifiers::NONE, VK_ENTER);
}

/// The text up to the first comma of each place row.
fn names(window: &Window) -> Vec<String> {
    (0..12)
        .map_while(|at| window.try_element(&format!("place-{at}")))
        .map(|row| row.name().split(',').next().unwrap_or_default().to_owned())
        .collect()
}

#[track_caller]
fn wait_names(window: &Window, expected: &[&str]) {
    wait_until(&format!("the places {expected:?}"), || {
        names(window) == expected
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn cv03_dst_gap_asks_and_changes_nothing_until_answered() {
    let Some(desk) = Desk::acquire("CV-03") else {
        return;
    };
    let app = App::launch("CV-03", &settings(NEW_YORK));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    set_moment(&desk, &window, "2027-03-13", "12:00");
    wait_name(&window, "place-0", "12:00");
    wait_name(&window, "place-1", "17:00");
    let rows = || ["place-0", "place-1"].map(|id| window.element(id).name());

    retype(&desk, &window, "zone-time", "02:30");
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_name(&window, "place-0", "02:30");
    wait_name(&window, "place-1", "07:30");
    retype(&desk, &window, "zone-date", "2027-03-14");
    let before = rows();
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_until("the banner and its two answers", || {
        window.try_element("zone-choice-0").is_some()
            && window.try_element("zone-choice-1").is_some()
            && window.shows("does not exist in New York City")
    });
    assert_eq!(rows(), before, "the moment moved before the answer");

    window.click(&desk, "zone-choice-1");
    wait_name(&window, "place-0", "03:30");
    wait_name(&window, "place-1", "07:30");
    wait_until("the banner to go", || {
        window.try_element("zone-choice-0").is_none()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn cv04_places_are_added_ordered_copied_and_kept() {
    let Some(desk) = Desk::acquire("CV-04") else {
        return;
    };
    let mut app = App::launch("CV-04", &settings(HANOI));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    wait_names(&window, &["Hanoi", "London"]);

    window.click(&desk, "place-add");
    wait_focus(&window, "place-filter");
    window.type_text(&desk, "Tokyo");
    wait_name(&window, "place-result-0", "Tokyo");
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_names(&window, &["Hanoi", "London", "Tokyo"]);

    // row buttons are on the selected row
    window.click(&desk, "place-2");
    window.click(&desk, "place-2-up");
    wait_names(&window, &["Hanoi", "Tokyo", "London"]);
    window.click(&desk, "place-1-home");
    wait_until("the new home to be saved", || {
        saved(&app, "converter", "home").as_deref() == Some("1")
    });

    set_moment(&desk, &window, "2027-03-14", "23:00");
    wait_name(&window, "place-0", "21:00");
    wait_name(&window, "place-2", "14:00");

    let text = "Hanoi: Sun 2027-03-14 21:00 (UTC+07:00)\r\n\
                Tokyo: Sun 2027-03-14 23:00 (UTC+09:00)\r\n\
                London: Sun 2027-03-14 14:00 (UTC+00:00)";
    if let Some((_clipboard, copies)) = Copies::new(&desk) {
        // the restart below does not depend on the copy
        let _ = copies.copy(text, || window.click(&desk, "zone-copy"));
    }

    app.restart();
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    wait_names(&window, &["Hanoi", "Tokyo", "London"]);
    // the file is not rewritten by a start: only the row shows that home was loaded
    wait_name(&window, "place-1", ", home");
    assert_eq!(saved(&app, "converter", "home").as_deref(), Some("1"));
}
