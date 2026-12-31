//! Graphics, displays, disks, network, audio, cameras, Bluetooth, battery, fans and problems.

use tt_core::perf::Reading;
use tt_core::perf::system::*;

use super::{Group, NO_FAN_READING, Row, each, note};
use crate::format::{bits_per_second, bytes, celsius, percent, rpm};
use crate::system::names;

pub(super) fn adapter(adapter: &GraphicsAdapter, group: &mut Group) {
    let GraphicsAdapter {
        name,
        dedicated_memory,
        driver_version,
        driver_date,
        displays,
    } = adapter;
    group.copied("Name", Ok(names::device(name)));
    group.copied("Dedicated memory", dedicated_memory.map(bytes));
    group.copied("Driver version", driver_version.clone());
    group.copied("Driver date", driver_date.clone());
    let driven = if displays.is_empty() {
        "None".to_owned()
    } else {
        displays.join(", ")
    };
    group.copied("Displays", Ok(driven));
}

pub(super) fn displays(displays: &[Display]) -> Vec<Group> {
    let several = displays.len() > 1;
    each(
        displays,
        "Display",
        "No displays found.",
        |display, group| {
            let Display {
                name,
                size_inches,
                resolution,
                refresh_hz,
                scale_percent,
                hdr,
                connection,
                color_depth_bits,
                primary,
            } = display;
            group.copied("Name", name.clone());
            if several {
                let main = if *primary { "Yes" } else { "No" };
                group.copied("Main display", Ok(main.to_owned()));
            }
            group.copied("Resolution", resolution.map(pixels));
            group.copied("Refresh rate", refresh_hz.map(hertz));
            group.copied("Scale", scale_percent.map(|scale| format!("{scale} %")));
            group.copied("Size", size_inches.map(|size| format!("{size:.1} in")));
            group.copied(
                "Colour depth",
                color_depth_bits.map(|bits| format!("{bits} bits per channel")),
            );
            let hdr = hdr.map(|hdr| match hdr {
                Hdr::On => "On".to_owned(),
                Hdr::Off => "Off".to_owned(),
                Hdr::Unsupported => "Not supported".to_owned(),
            });
            group.copied("HDR", hdr);
            group.copied("Connection", connection.clone());
        },
    )
}

pub(in crate::system) fn pixels(size: Resolution) -> String {
    format!("{} × {}", size.width, size.height)
}

/// One decimal only where it says something: `144 Hz`, `59.9 Hz`.
pub(in crate::system) fn hertz(value: f32) -> String {
    let text = format!("{value:.1}");
    format!("{} Hz", text.strip_suffix(".0").unwrap_or(&text))
}

pub(super) fn disk(disk: &PhysicalDisk, group: &mut Group) {
    let PhysicalDisk {
        model,
        size,
        kind,
        bus,
        health,
        wear_percent,
        temperature_celsius,
        firmware,
        volumes,
    } = disk;
    group.copied("Model", model.clone());
    group.copied("Size", size.map(bytes));
    let kind = kind.map(|kind| match kind {
        DiskKind::Ssd => "SSD".to_owned(),
        DiskKind::Hdd => "HDD".to_owned(),
    });
    group.copied("Type", kind);
    group.copied("Bus", bus.clone());
    group.copied("Firmware", firmware.clone());
    let health = health.map(|health| match health {
        DiskHealth::Healthy => "Healthy".to_owned(),
        DiskHealth::Warning => "Warning".to_owned(),
        DiskHealth::Unhealthy => "Unhealthy".to_owned(),
    });
    group.copied("Health", health);
    group.copied("Wear", wear_percent.map(|wear| percent(wear.into())));
    group.copied("Temperature", temperature_celsius.map(celsius));
    for volume in volumes {
        volume_row(volume, group);
    }
}

fn volume_row(volume: &Volume, group: &mut Group) {
    let Volume {
        letter,
        system,
        file_system,
        total,
        free,
    } = volume;
    let label = if *system {
        format!("{letter}: (Windows)")
    } else {
        format!("{letter}:")
    };
    let space = total.and_then(|total| Ok((total, (*free)?)));
    let parts = [
        file_system.clone().ok(),
        space
            .ok()
            .map(|(total, free)| format!("{} free of {}", bytes(free), bytes(total))),
    ];
    let value = parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let used = space
        .ok()
        .filter(|&(total, _)| total > 0)
        .map(|(total, free)| (total.saturating_sub(free) as f64 / total as f64) as f32);
    if value.is_empty() {
        group.copied(label, space.map(|_| String::new()));
    } else {
        group.rows.push(Row {
            label,
            value,
            copied: true,
            used,
        });
    }
}

/// The connected adapters first.
pub(super) fn network(info: &NetworkInfo) -> Vec<Group> {
    let NetworkInfo { adapters } = info;
    let mut adapters: Vec<&NetworkAdapter> = adapters.iter().collect();
    adapters.sort_by_key(|a| a.state != Ok(LinkState::Connected));
    each(
        &adapters,
        "Adapter",
        "No network adapters found.",
        |adapter, group| network_adapter(adapter, group),
    )
}

/// The addresses identify the PC: shown, never copied.
fn network_adapter(adapter: &NetworkAdapter, group: &mut Group) {
    let NetworkAdapter {
        description,
        kind,
        state,
        link_speed_bps,
        mac,
        ipv4,
        ipv6,
        gateways,
        dns,
        driver_version,
        driver_date,
    } = adapter;
    group.copied("Description", Ok(names::device(description)));
    group.copied("Type", Ok(network_kind(*kind).to_owned()));
    let connected = *state == Ok(LinkState::Connected);
    let state = state.map(|state| match state {
        LinkState::Connected => "Connected".to_owned(),
        LinkState::Disconnected => "Not connected".to_owned(),
    });
    group.copied("State", state);
    if connected {
        group.copied(
            "Link speed",
            link_speed_bps.map(|bits| bits_per_second(bits as f64)),
        );
    }
    for (label, list) in [
        ("IPv4 address", ipv4),
        ("IPv6 address", ipv6),
        ("Gateway", gateways),
        ("DNS servers", dns),
    ] {
        if !list.is_empty() {
            group.shown(label, Ok(list.join(", ")));
        }
    }
    group.shown("MAC address", mac.clone());
    group.copied("Driver version", driver_version.clone());
    group.copied("Driver date", driver_date.clone());
}

pub(in crate::system) fn network_kind(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::Ethernet => "Ethernet",
        NetworkKind::WiFi => "Wi-Fi",
        NetworkKind::Other => "Other",
    }
}

/// One block per endpoint; only the adapter driver is ever copied.
pub(super) fn audio(info: &AudioInfo) -> Vec<Group> {
    let AudioInfo { devices } = info;
    if devices.is_empty() {
        return vec![note("No audio devices found.", false)];
    }
    let group = |device: &AudioDevice| {
        let AudioDevice {
            name,
            direction,
            is_default,
            adapter_driver,
        } = device;
        let label = match (direction, is_default) {
            (AudioDirection::Output, true) => "Output (default)",
            (AudioDirection::Output, false) => "Output",
            (AudioDirection::Input, true) => "Input (default)",
            (AudioDirection::Input, false) => "Input",
        };
        let mut group = Group::default();
        group.shown(label, Ok(name.clone()));
        group.copied("Adapter driver", adapter_driver.clone());
        group
    };
    devices.iter().map(group).collect()
}

pub(super) fn camera(camera: &Camera, group: &mut Group) {
    let Camera { name, driver } = camera;
    group.copied("Name", Ok(name.clone()));
    group.copied("Driver", driver.clone());
}

pub(super) fn bluetooth(info: &BluetoothInfo) -> Vec<Group> {
    let BluetoothInfo { adapters, paired } = info;
    let mut own = Group::default();
    for BluetoothAdapter { name } in adapters {
        own.copied("Adapter", Ok(name.clone()));
    }
    if adapters.is_empty() {
        own = note("No Bluetooth adapter found.", true);
    }
    let mut others = Group::default();
    match paired {
        Ok(paired) if paired.is_empty() => others = note("No paired devices.", false),
        Ok(paired) => {
            for PairedDevice { name } in paired {
                others.shown("Paired device", Ok(name.clone()));
            }
        }
        Err(reason) => others.shown("Paired devices", Err(*reason)),
    }
    vec![own, others]
}

pub(super) fn battery(info: &BatteryInfo) -> Vec<Group> {
    let BatteryInfo {
        batteries,
        charge_percent,
        power,
    } = info;
    if batteries.is_empty() {
        return vec![note("No battery found.", true)];
    }
    let mut now = Group::default();
    now.copied("Charge", charge_percent.map(percent));
    let power = power.map(|power| match power {
        BatteryPower::OnBattery => "On battery".to_owned(),
        BatteryPower::Charging => "Charging".to_owned(),
        BatteryPower::PluggedIn => "Plugged in".to_owned(),
    });
    now.copied("Power", power);
    let mut groups = vec![now];
    groups.extend(each(batteries, "Battery", "", capacity));
    groups
}

fn capacity(battery: &BatteryCapacity, group: &mut Group) {
    let BatteryCapacity {
        design_mwh,
        full_mwh,
        wear_percent,
        cycles,
        chemistry,
    } = battery;
    group.copied("Design capacity", design_mwh.map(watt_hours));
    group.copied("Full charge capacity", full_mwh.map(watt_hours));
    group.copied("Wear", wear_percent.map(percent));
    let cycles: Reading<String> = cycles.map(|n| n.to_string());
    group.copied("Charge cycles", cycles);
    group.copied("Chemistry", chemistry.clone());
}

pub(in crate::system) fn watt_hours(mwh: u64) -> String {
    format!("{:.1} Wh", mwh as f64 / 1_000.0)
}

/// Without any reading, one sentence stands for all fans.
pub(super) fn cooling(info: &CoolingInfo) -> Group {
    let CoolingInfo { fans } = info;
    if fans.iter().all(|fan| fan.speed.is_err()) {
        return note(NO_FAN_READING, true);
    }
    let mut group = Group::default();
    for Fan { kind, speed } in fans {
        let label = match kind {
            FanKind::Cpu => "CPU fan",
            FanKind::Gpu => "GPU fan",
        };
        let speed = speed.map(|speed| match speed {
            FanSpeed::Rpm(value) => rpm(value),
            FanSpeed::Percent(value) => format!("{value} %"),
        });
        group.copied(label, speed);
    }
    group
}

pub(super) fn problem(device: &ProblemDevice, group: &mut Group) {
    let ProblemDevice { name, code } = device;
    group.copied("Name", Ok(name.clone()));
    group.copied("Problem code", Ok(code.to_string()));
}
