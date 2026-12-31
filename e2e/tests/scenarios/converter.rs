//! CV-01 (units) and CV-02 (a Unix time), from the spec's scenarios.
//!
//! What the Converter copies is a normal clipboard entry, so the copy at the end of each needs
//! `TINYTOYS_E2E_HISTORY=1`; without it only the copy steps are left out, and reported as
//! skipped.

use e2e::{App, Desk, wait_until};
use tt_win::input::Modifiers;

use crate::color_picker_copy::Copies;
use crate::common::{VK_ENTER, wait_value};
use crate::converter_support::*;

#[test]
#[ignore = "uses the real desktop"]
fn cv01_units() {
    let Some(desk) = Desk::acquire("CV-01") else {
        return;
    };
    let app = App::launch("CV-01", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    // the digits follow the user's locale
    let decimal = tt_win::locale::separators().decimal;
    let result = format!("160{decimal}02");
    wait_focus(&window, "unit-query");

    window.type_text(&desk, "5 ft 3 in to cm");
    wait_value(&window, "value-to", &result);
    wait_value(&window, "unit-from", "ft + in");

    // Enter in the input copies the result; the window stays
    if let Some((_clipboard, copies)) = Copies::new(&desk)
        && copies.copy(&result, || window.press(&desk, Modifiers::NONE, VK_ENTER))
    {
        wait_until("the toast", || window.shows(&format!("Copied {result}")));
    }

    // the edited result is the source: 254 cm come from 100 in
    retype(&desk, &window, "value-to", "254");
    wait_value(&window, "unit-query", "100");
    // the old result, 254 cm, becomes the input
    window.click(&desk, "unit-swap");
    wait_value(&window, "unit-query", "254");
    wait_value(&window, "value-to", "100");
    for (id, symbol) in [("unit-from", "cm"), ("unit-to", "in")] {
        wait_until(&format!("{id} to be {symbol}"), || {
            let value = window.try_element(id).and_then(|e| e.value());
            value.is_some_and(|value| value.starts_with(symbol))
        });
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn cv02_time() {
    let Some(desk) = Desk::acquire("CV-02") else {
        return;
    };
    let app = App::launch("CV-02", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    wait_focus(&window, "unit-query");
    window.press(&desk, CTRL, KEY_2);
    wait_focus(&window, "time-input");

    window.type_text(&desk, "1798761600");
    wait_until("the number to be read as seconds", || {
        let line = window.try_element("time-readas");
        line.is_some_and(|line| line.name().contains("Unix seconds"))
    });
    let row = "time-out-iso-8601-utc";
    let value = "2027-01-01T00:00:00Z";
    wait_until("the ISO 8601 UTC row", || {
        window
            .try_element(row)
            .is_some_and(|r| r.name().ends_with(value))
    });

    // the click selects the row and gives the list the keyboard
    window.click(&desk, row);
    wait_until("the row to be selected", || {
        window.element(row).selected() == Some(true)
    });
    if let Some((_clipboard, copies)) = Copies::new(&desk)
        && copies.copy(value, || window.press(&desk, Modifiers::NONE, VK_ENTER))
    {
        wait_until("the toast", || window.shows(&format!("Copied {value}")));
    }
}
