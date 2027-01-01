//! Pictures of the header strip with the Overlay toggle and the settings button, as
//! `window-header-*.png`, and its rule: nothing of it may overlap or leave the window.

use slint::platform::Key;
use tt_core::settings::PerformanceTab;

use super::Screen;

/// The widths the header is drawn at, with a height of each size class.
const SIZES: [(u32, u32); 4] = [(720, 480), (860, 560), (960, 640), (1280, 720)];

/// Nothing of the header overlaps anything else or leaves the window.
fn whole(screen: &Screen, tab: i32, width: u32) {
    let mut ids = vec![
        "perf-tab-processes",
        "perf-tab-performance",
        "perf-tab-system",
        "perf-tab-connections",
        "perf-overlay",
        "perf-app-settings",
    ];
    if tab == 1 {
        ids.extend(["perf-interval-1", "perf-pause"]);
    }
    if tab == 2 {
        ids.extend(["sys-refresh", "sys-copy-all"]);
    }
    let mut row: Vec<(&str, f32, f32)> = Vec::new();
    for id in ids {
        let found = screen.rig.element(id);
        let at = found.absolute_position();
        let size = found.size();
        assert!(
            at.x >= 0.0 && at.x + size.width <= width as f32,
            "{id} leaves the window at {width}"
        );
        row.push((id, at.x, size.width));
    }
    for (at, (one, x1, w1)) in row.iter().enumerate() {
        for (other, x2, w2) in row.iter().skip(at + 1) {
            assert!(
                *x1 + *w1 <= *x2 || *x2 + *w2 <= *x1,
                "{one} overlaps {other} at {width}"
            );
        }
    }
}

fn header_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    // set by hand: the module's half of the toggle is other tests' part
    let ui = || screen.rig.window.ui();
    for (tab, key, name) in [(1, "2", "performance"), (2, "3", "system")] {
        screen.key(&[Key::Control], key);
        for (width, height) in SIZES {
            screen.draw(&format!("header-{name}-{width}-off"), width, height, 1.0);
            whole(&screen, tab, width);
            ui().set_overlay_shown(true);
            screen.settle();
            screen.draw(&format!("header-{name}-{width}-on"), width, height, 1.0);
            whole(&screen, tab, width);
            ui().set_overlay_shown(false);
            screen.settle();
        }
    }
}

macro_rules! renders {
    ($($test:ident => $theme:literal;)*) => {
        $(#[test]
        fn $test() {
            header_states($theme);
        })*
    };
}

renders! {
    header_light => "light";
    header_dark => "dark";
}
