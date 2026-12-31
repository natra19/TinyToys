//! The Performance tab: devices, states, readouts.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::perf::{DeviceId, Unavailable};
use tt_core::settings::PerformanceTab;

use crate::window::fake::*;

fn start() -> Rig {
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    for step in 1..=3 {
        rig.devices(devices(step));
    }
    rig
}

fn value(rig: &Rig, id: &str) -> String {
    rig.element(id)
        .accessible_value()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn it_loads_before_the_first_sample() {
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    assert!(rig.find("perf-message").is_some());
    assert!(rig.find("perf-device-cpu").is_none());
}

#[test]
fn the_rail_lists_devices_and_arrows_move_between_them() {
    let rig = start();
    assert!(rig.label("perf-device-cpu").starts_with("CPU, "));
    assert_eq!(rig.label("perf-title"), "CPU");
    rig.key(Key::DownArrow);
    assert_eq!(rig.label("perf-title"), "Memory");
    assert_eq!(rig.last_demand().device_details, Some(DeviceId::Memory));
    // End is the History entry below the devices; Up from it is the last device
    rig.key(Key::End);
    assert!(rig.find("perf-title").is_none());
    rig.key(Key::UpArrow);
    assert_eq!(rig.label("perf-title"), "Battery");
    rig.key(Key::Home);
    assert_eq!(rig.label("perf-title"), "CPU");
}

#[test]
fn a_device_that_disappears_gives_the_selection_to_the_processor() {
    let rig = start();
    rig.click("perf-device-gpu-1");
    let mut without = devices(4);
    without.retain(|d| d.id != DeviceId::Gpu(1));
    rig.devices(without);
    assert_eq!(rig.label("perf-title"), "CPU");
    assert_eq!(rig.last_demand().device_details, Some(DeviceId::Cpu));
}

#[test]
fn missing_values_give_one_reason() {
    let rig = start();
    rig.click("perf-device-disk-0");
    rig.devices(devices(5));
    assert_eq!(
        rig.label("perf-value-temperature"),
        "Temperature: Not available. This disk does not report temperature."
    );
}

#[test]
fn a_sleeping_gpu_has_a_message_and_no_graphs() {
    let rig = start();
    rig.click("perf-device-gpu-1");
    let mut asleep = devices(5);
    asleep[4] = gpu(5, true);
    rig.devices(asleep);
    assert!(rig.label("perf-device-gpu-1").ends_with("Asleep"));
    assert_eq!(rig.label("perf-message"), Unavailable::Asleep.message());
    assert!(rig.find("perf-graph-gpu-1").is_none());
}

#[test]
fn graphs_say_their_statistics_and_read_points_by_keys_and_pointer() {
    let rig = start();
    assert!(value(&rig, "perf-graph-cpu").starts_with("Current "));
    let graph = rig.element("perf-graph-cpu");
    let (at, size) = (graph.absolute_position(), graph.size());
    assert!(rig.find("perf-graph-cpu-readout").is_none());
    let position = LogicalPosition::new(at.x + size.width - 2.0, at.y + size.height / 2.0);
    let window = rig.window.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    rig.settle();
    assert!(rig.label("perf-graph-cpu-readout").starts_with("0 s ago: "));
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: slint::platform::PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: slint::platform::PointerEventButton::Left,
    });
    rig.key(Key::LeftArrow);
    assert!(rig.label("perf-graph-cpu-readout").starts_with("1 s ago: "));
    rig.key(Key::RightArrow);
    assert!(rig.label("perf-graph-cpu-readout").starts_with("0 s ago: "));
}

#[test]
fn per_core_shows_one_graph_per_processor() {
    let rig = start();
    rig.click("perf-per-core");
    rig.devices(devices(5));
    assert!(rig.find("perf-graph-cpu").is_none());
    assert!(rig.find("perf-graph-cpu-core-11").is_some());
    rig.click("perf-total");
    assert!(rig.find("perf-graph-cpu").is_some());
}

#[test]
fn a_new_series_is_collecting() {
    let rig = Rig::testing_with(Options {
        tab: PerformanceTab::Performance,
        ..Options::default()
    });
    let mut first = devices(1);
    if let tt_core::perf::DeviceData::Cpu(cpu) = &mut first[0].data {
        cpu.total = Err(Unavailable::NotMeasuredYet);
        cpu.power_watts = Err(Unavailable::NoPowerMeter);
    }
    rig.devices(first);
    assert_eq!(value(&rig, "perf-graph-cpu"), "Collecting...");
    assert_eq!(
        value(&rig, "perf-graph-cpu-10"),
        "Not available. This PC has no power meter for the processor."
    );
}
