//! PM-05 (lifetime) and PM-06 (graphs). No screenshots on failure: the window lists the user's
//! processes and devices.

use e2e::{App, Desk, Element, Window, hold_hotkey, wait_for, wait_until};
use tt_win::input::Modifiers;

use crate::common::{CHORD, go_to, wait_saved};
use crate::converter_support::CTRL;
use crate::performance_support::*;

#[test]
#[ignore = "uses the real desktop"]
fn pm05_lifetime() {
    let Some(desk) = Desk::acquire("PM-05") else {
        return;
    };
    let is_free = || hold_hotkey(CHORD, OPEN).is_some();
    if !is_free() {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return;
    }
    let app = App::launch("PM-05", &settings()).without_screenshots();
    let page = app.open_settings();
    page.activate(&desk);
    press_hotkey(&desk, &page);
    let window = wait_open(&app);
    window.element("proc-list");

    window.press(&desk, CTRL, KEY_P);
    wait_until("Paused in the status line", || window.shows("Paused"));
    window.press(&desk, CTRL, KEY_P);
    wait_until("the list to run again", || !window.shows("Paused"));

    window.minimize();
    wait_until("the window minimized", || !window.target().is_foreground());
    window.restore();
    window.activate(&desk);
    window.element("proc-list");

    window.press(&desk, CTRL, KEY_W);
    wait_closed(&app);
    page.activate(&desk);
    press_hotkey(&desk, &page);
    let window = wait_open(&app);
    // the hotkey closes the focused window
    press_hotkey(&desk, &window);
    wait_closed(&app);
    page.activate(&desk);
    press_hotkey(&desk, &page);
    wait_open(&app);

    page.activate(&desk);
    go_to(&desk, &page, "nav-performance", "open-performance");
    page.click(&desk, "switch-performance");
    wait_saved(&app, "performance", "enabled", "false");
    wait_closed(&app);
    wait_until("the hotkey to be released", is_free);
    wait_until("the Open button to be disabled", || {
        !page.element("open-performance").is_enabled()
    });
}

/// `Not available` alone says nothing.
fn has_reason(text: &str) -> bool {
    text.find("Not available").is_none_or(|at| {
        !text[at + "Not available".len()..]
            .trim_matches(['.', ':', ' '])
            .is_empty()
    })
}

fn settled(element: &Element) -> Option<String> {
    let value = element.value()?;
    let waiting = value.is_empty()
        || ["Collecting...", "Loading..."]
            .iter()
            .any(|w| value.contains(w));
    (!waiting).then_some(value)
}

fn check_device(desk: &Desk, window: &Window, id: &str) {
    window.click(desk, id);
    wait_until("the device to be selected", || {
        window.element(id).selected() == Some(true)
    });
    let label = window.element(id).name();
    let value = label.rsplit(", ").next().unwrap_or_default();
    assert!(!value.is_empty(), "{id} shows no value");

    // a sleeping GPU has its message and nothing else
    if value == "Asleep" {
        assert!(window.element("perf-message").name().contains("asleep"));
        return;
    }
    let graphs = wait_for("every graph to have a value", || {
        let graphs = window.elements_with_prefix("perf-graph-");
        let values: Option<Vec<String>> = graphs.iter().map(settled).collect();
        values.filter(|values| !values.is_empty())
    });
    for graph in graphs {
        assert!(
            graph.starts_with("Current ") || graph.starts_with("Not available"),
            "{id}: a graph says neither"
        );
        assert!(has_reason(&graph), "{id}: a graph gives no reason");
    }
    let pending = |text: &str| text.contains("Collecting...") || text.contains("Loading...");
    let tiles = wait_for("every tile to have a value", || {
        let tiles = window.elements_with_prefix("perf-value-");
        (!tiles.iter().any(|tile| pending(&tile.name()))).then_some(tiles)
    });
    assert!(!tiles.is_empty(), "{id} has no value tile");
    for tile in tiles {
        let text = tile.name();
        let value = text.split_once(": ").map_or("", |(_, value)| value.trim());
        assert!(!value.is_empty(), "{id}: {} has no value", tile.id());
        assert!(has_reason(&text), "{id}: {} gives no reason", tile.id());
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn pm06_graphs() {
    let Some(desk) = Desk::acquire("PM-06") else {
        return;
    };
    let app = App::launch("PM-06", &settings()).without_screenshots();
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    window.click(&desk, "perf-tab-performance");
    let devices: Vec<String> = wait_for("the devices", || {
        let found = window.elements_with_prefix("perf-device-");
        (!found.is_empty()).then(|| found.iter().map(Element::id).collect())
    });
    for id in devices {
        check_device(&desk, &window, &id);
    }
    window.press(&desk, Modifiers::NONE, crate::common::VK_ESCAPE);
    assert!(perf_window(&app).is_some(), "Esc closed the window");
}
