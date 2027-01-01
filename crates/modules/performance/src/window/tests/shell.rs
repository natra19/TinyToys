//! Tabs, keys, demand, narrow widths and ids.

use slint::platform::Key;
use tt_core::perf::{Demand, DeviceId, Parts};
use tt_core::settings::{PerformanceTab, UpdateSeconds};

use crate::window::fake::*;

const NO_PARTS: Parts = Parts {
    cpu: false,
    cpu_heat: false,
    cpu_power: false,
    memory: false,
    disk: false,
    network: false,
    gpu: false,
    gpu_sensors: false,
    battery: false,
};
const PROCESSES: Demand = Demand {
    processes: true,
    process_snapshot: false,
    connections: false,
    device_summaries: false,
    device_details: None,
    parts: NO_PARTS,
    firmware_zones: false,
    vendor_disks: false,
};

fn performance(device: DeviceId) -> Demand {
    Demand {
        processes: false,
        process_snapshot: false,
        connections: false,
        device_summaries: true,
        device_details: Some(device),
        parts: NO_PARTS,
        firmware_zones: false,
        vendor_disks: false,
    }
}

#[test]
fn demand_follows_the_tab_pause_minimizing_and_closing() {
    let rig = Rig::testing();
    assert_eq!(rig.last_demand(), PROCESSES);
    rig.press(&[Key::Control], "2");
    assert_eq!(rig.last_demand(), performance(DeviceId::Cpu));
    assert_eq!(
        rig.host.settings.borrow().performance.last_tab,
        PerformanceTab::Performance
    );
    rig.press(&[Key::Control], "p");
    assert!(rig.last_demand().is_nothing());
    rig.press(&[Key::Control], "p");
    assert_eq!(rig.last_demand(), performance(DeviceId::Cpu));
    rig.window.minimized(true);
    assert!(rig.last_demand().is_nothing());
    rig.window.minimized(false);
    assert_eq!(rig.last_demand(), performance(DeviceId::Cpu));
    rig.press(&[Key::Control, Key::Shift], Key::Tab);
    assert_eq!(rig.last_demand(), PROCESSES);
    let engine = rig.engine.clone();
    drop(rig);
    let last = engine.0.borrow().last().cloned();
    assert!(matches!(last, Some(Call::Watch(d, _)) if d.is_nothing()));
}

#[test]
fn opening_a_tab_again_retries_and_f5_samples() {
    let rig = Rig::testing();
    rig.press(&[Key::Control], "2");
    assert!(!rig.calls().contains(&Call::Retry));
    rig.press(&[Key::Control], "1");
    assert!(rig.calls().contains(&Call::Retry));
    rig.key(Key::F5);
    assert!(rig.calls().contains(&Call::SampleNow));
    rig.press(&[Key::Control], "p");
    rig.clear();
    rig.key(Key::F5);
    assert!(rig.calls().is_empty());
}

#[test]
fn a_paused_view_stays_and_says_so() {
    let rig = Rig::testing();
    rig.fill();
    rig.press(&[Key::Control], "p");
    assert!(rig.label("proc-status").ends_with("Paused"));
    let rows = rig.rows();
    rig.processes(list(&processes()[..2], 9));
    assert_eq!(rig.rows(), rows);
}

#[test]
fn the_interval_is_saved_and_watched() {
    let rig = Rig::testing();
    rig.press(&[Key::Control], "2");
    rig.click("perf-interval-5");
    assert_eq!(
        rig.host.settings.borrow().performance.update_seconds,
        UpdateSeconds::Five
    );
    let watched = rig.calls().into_iter().rev().find_map(|c| match c {
        Call::Watch(_, interval) => Some(interval.as_secs()),
        _ => None,
    });
    assert_eq!(watched, Some(5));
}

#[test]
fn ctrl_w_closes_later_and_escape_never_does() {
    let rig = Rig::testing();
    for _ in 0..3 {
        rig.key(Key::Escape);
    }
    assert_eq!(rig.closed.get(), 0);
    rig.press(&[Key::Control], "w");
    assert_eq!(rig.closed.get(), 1);
}

#[test]
fn escape_clears_the_filter_and_ctrl_f_reaches_the_search_box() {
    let rig = Rig::testing();
    rig.fill();
    rig.press(&[Key::Control], "f");
    rig.press(&[], "w");
    rig.press(&[], "r");
    assert_eq!(rig.names(), ["Sample Writer"]);
    rig.key(Key::Escape);
    assert!(rig.rows().len() > 3);
    assert_eq!(
        rig.element("proc-search").accessible_value().as_deref(),
        Some("")
    );
}

#[test]
fn narrow_windows_drop_pid_then_io_and_lay_details_over_the_list() {
    let rig = Rig::testing();
    rig.fill();
    assert!(rig.find("proc-col-pid").is_some() && rig.find("proc-col-io").is_some());
    rig.resize(860, 520);
    assert!(rig.find("proc-col-pid").is_some() && rig.find("proc-col-io").is_some());
    rig.resize(820, 520);
    assert!(rig.find("proc-col-pid").is_none());
    assert!(rig.find("proc-col-io").is_none());
    rig.resize(720, 480);
    assert!(rig.find("proc-col-io").is_none());
    let width = |id: &str| rig.element(id).size().width;
    let list = width("proc-list");
    rig.key(Key::DownArrow);
    rig.click("proc-details-button");
    assert_eq!(width("proc-list"), list, "the panel overlays");
    rig.resize(960, 640);
    assert!(width("proc-list") < 700.0, "the panel is beside");
}

#[test]
fn every_control_has_its_id_and_a_label() {
    let rig = Rig::testing();
    rig.fill();
    let ids = [
        "perf-window",
        "perf-tab-processes",
        "perf-tab-performance",
        "perf-tab-connections",
        "perf-overlay",
        "perf-app-settings",
        "proc-file-users",
        "proc-find-window",
        "proc-search",
        "proc-filter",
        "proc-group",
        "proc-end",
        "proc-details-button",
        "proc-list",
        "proc-col-name",
        "proc-col-pid",
        "proc-col-cpu",
        "proc-col-memory",
        "proc-col-io",
        "proc-col-gpu",
    ];
    for id in ids {
        assert!(!rig.label(id).is_empty(), "{id}");
    }
    rig.press(&[Key::Control], "4");
    for id in [
        "conn-search",
        "conn-filter",
        "conn-list",
        "conn-col-protocol",
        "conn-col-local-port",
        "conn-col-process",
    ] {
        assert!(!rig.label(id).is_empty(), "{id}");
    }
    rig.press(&[Key::Control], "2");
    rig.devices(devices(1));
    for id in [
        "perf-interval",
        "perf-pause",
        "perf-device-cpu",
        "perf-device-disk-0",
        "perf-graph-cpu",
        "perf-value-clock",
    ] {
        assert!(!rig.label(id).is_empty(), "{id}");
    }
}

#[test]
fn the_overlay_toggle_clicks_through_and_its_hint_follows_the_shortcut() {
    let rig = Rig::testing();
    rig.click("perf-overlay");
    assert_eq!(rig.toggled.get(), 1, "the click reaches the module");
    assert_eq!(
        rig.element("perf-overlay").accessible_checkable(),
        Some(true)
    );
    assert_eq!(
        rig.element("perf-overlay")
            .accessible_description()
            .as_deref(),
        Some("Show the overlay (Alt+Shift+O)")
    );
    // the shortcut the settings now give
    let mut stored = rig.host.settings.borrow().performance.clone();
    stored.overlay.toggle_hotkey = None;
    rig.window.settings_changed(&stored);
    assert_eq!(
        rig.element("perf-overlay")
            .accessible_description()
            .as_deref(),
        Some("Show the overlay")
    );
    rig.window.overlay_shown(true);
    assert_eq!(rig.element("perf-overlay").accessible_checked(), Some(true));
    assert_eq!(
        rig.element("perf-overlay")
            .accessible_description()
            .as_deref(),
        Some("Hide the overlay")
    );
}
