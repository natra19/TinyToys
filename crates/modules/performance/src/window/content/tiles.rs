//! The value tiles of one device, with `Not available` and one reason where a value is missing.

use tt_core::perf::{
    BatterySample, BatteryState, CpuSample, CpuTemperature, DeviceData, DeviceSample, DiskSample,
    GpuSample, MemorySample, NetworkSample, Reading, Unavailable,
};

use super::degrees;
use crate::format::{
    bits_per_second, bytes, bytes_per_second, celsius, gigahertz, percent, rpm, uptime, watts,
};

pub(crate) const LOADING: &str = "Loading...";

pub(crate) const THERMAL_NOTE: &str =
    "A temperature the firmware reports. It may not be the processor.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TileText {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) value: String,
    pub(crate) note: String,
    pub(crate) missing: bool,
}

/// The values the large reading at the top of a device already says.
const REPEATS: [&str; 4] = ["utilization", "used", "active", "charge"];

/// Collects the tiles; `pending` while the details of the selected device were not read yet.
struct Tiles {
    all: Vec<TileText>,
    pending: bool,
}

impl Tiles {
    fn add<T>(
        &mut self,
        id: &'static str,
        name: &'static str,
        value: Reading<T>,
        text: impl FnOnce(T) -> String,
    ) {
        self.noted(id, name, value, text, "");
    }

    fn noted<T>(
        &mut self,
        id: &'static str,
        name: &'static str,
        value: Reading<T>,
        text: impl FnOnce(T) -> String,
        note: &str,
    ) {
        let (value, note, missing) = match value {
            Ok(value) => (text(value), note.to_owned(), false),
            Err(Unavailable::NotReported) if self.pending => {
                (LOADING.to_owned(), String::new(), true)
            }
            Err(Unavailable::NotMeasuredYet) => ("Collecting...".to_owned(), String::new(), true),
            Err(reason) => ("Not available".to_owned(), capital(reason.reason()), true),
        };
        self.all.push(TileText {
            id,
            name,
            value,
            note,
            missing,
        });
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn temperature_tile(tiles: &mut Tiles, temperature: &Reading<CpuTemperature>) {
    match temperature {
        Ok(CpuTemperature::Asus(value)) => {
            tiles.add("temperature", "CPU temperature", Ok(*value), celsius);
        }
        Ok(CpuTemperature::ThermalZones(zones)) => {
            let mut note = THERMAL_NOTE.to_owned();
            if zones.len() > 1 {
                note = zones
                    .iter()
                    .map(|zone| format!("{}: {}", zone.name, celsius(zone.celsius)))
                    .collect::<Vec<_>>()
                    .join(", ");
            }
            let highest = degrees(temperature).map(|v| v as f32);
            tiles.noted("temperature", "Thermal zone", highest, celsius, &note);
        }
        Err(reason) => tiles.add(
            "temperature",
            "Thermal zone",
            Err::<f32, _>(*reason),
            celsius,
        ),
    }
}

pub(crate) fn tiles(sample: &DeviceSample, pending: bool) -> Vec<TileText> {
    let mut tiles = Tiles {
        all: Vec::new(),
        pending,
    };
    let t = &mut tiles;
    match &sample.data {
        DeviceData::Cpu(data) => cpu_tiles(t, data),
        DeviceData::Memory(data) => memory_tiles(t, data),
        DeviceData::Disk(data) => disk_tiles(t, data),
        DeviceData::Network(data) => network_tiles(t, data),
        DeviceData::Gpu(data) => gpu_tiles(t, data),
        DeviceData::Battery(data) => battery_tiles(t, data),
    }
    // the large reading already says these; a missing one stays for its reason
    tiles
        .all
        .retain(|tile| tile.missing || !REPEATS.contains(&tile.id));
    tiles.all
}

fn cpu_tiles(t: &mut Tiles, cpu: &CpuSample) {
    t.add("utilization", "Utilization", cpu.total, percent);
    t.add("clock", "Clock", cpu.clock_mhz, gigahertz);
    t.add("power", "Power, package", cpu.power_watts, watts);
    temperature_tile(t, &cpu.temperature);
    if let Some(fans) = cpu.fans {
        t.add("cpu-fan", "CPU fan", fans.cpu_rpm, rpm);
        t.add("gpu-fan", "GPU fan", fans.gpu_rpm, rpm);
    }
    t.add("processes", "Processes", cpu.processes, |v| v.to_string());
    t.add("threads", "Threads", cpu.threads, |v| v.to_string());
    t.add("uptime", "Uptime", cpu.uptime, uptime);
}

fn memory_tiles(t: &mut Tiles, m: &MemorySample) {
    t.add("used", "In use", m.used, bytes);
    t.add("total", "Total", m.total, bytes);
    t.add("available", "Available", m.available, bytes);
    let committed = m
        .committed
        .and_then(|used| m.commit_limit.map(|limit| (used, limit)));
    t.add("committed", "Committed", committed, |(used, limit)| {
        format!("{} / {}", bytes(used), bytes(limit))
    });
    t.add("cached", "Cached", m.cached, bytes);
}

fn disk_tiles(t: &mut Tiles, disk: &DiskSample) {
    t.add("active", "Active time", disk.active_percent, percent);
    t.add("read", "Read", disk.read_bytes_per_s, bytes_per_second);
    t.add("write", "Write", disk.write_bytes_per_s, bytes_per_second);
    t.add("temperature", "Temperature", disk.temperature, celsius);
}

fn network_tiles(t: &mut Tiles, net: &NetworkSample) {
    t.add(
        "receive",
        "Receive",
        net.receive_bits_per_s,
        bits_per_second,
    );
    t.add("send", "Send", net.send_bits_per_s, bits_per_second);
    let link = net.link_bits_per_s.map(|v| v as f64);
    t.add("link", "Link speed", link, bits_per_second);
}

fn gpu_tiles(t: &mut Tiles, gpu: &GpuSample) {
    t.add("utilization", "Utilization", gpu.utilization, percent);
    t.add("dedicated", "Dedicated memory", gpu.dedicated_used, bytes);
    t.add("temperature", "Temperature", gpu.temperature, celsius);
    t.add("power", "Power", gpu.power_watts, watts);
    t.add("clock", "Clock", gpu.clock_mhz, gigahertz);
    t.noted("fan", "Fan", gpu.fan_percent, percent, "Requested speed");
}

fn battery_tiles(t: &mut Tiles, b: &BatterySample) {
    t.add("charge", "Charge", b.charge_percent, percent);
    t.add("state", "State", b.state, |state| {
        state_text(state).to_owned()
    });
    t.add("rate", "Rate", b.rate_watts, watts);
    let pair = b.full_mwh.and_then(|full| b.design_mwh.map(|d| (full, d)));
    t.add(
        "capacity",
        "Full / design capacity",
        pair,
        |(full, design)| format!("{} / {} Wh", full / 1000, design / 1000),
    );
    let wear = pair.and_then(|(full, design)| {
        if design == 0 {
            return Err(Unavailable::NotReported);
        }
        Ok((1.0 - full as f32 / design as f32).max(0.0) * 100.0)
    });
    t.add("wear", "Wear", wear, percent);
    t.add("cycles", "Cycles", b.cycles, |v| v.to_string());
}

fn state_text(state: BatteryState) -> &'static str {
    match state {
        BatteryState::Charging => "Charging",
        BatteryState::Discharging => "Discharging",
        BatteryState::Idle => "Plugged in, not charging",
    }
}
