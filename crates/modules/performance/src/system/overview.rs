//! "What is this PC?": the PC's name and Windows as the heading, then one tile per area with
//! the line people look for and a short second one.

use tt_core::perf::system::*;

use super::names;
use super::state::{SectionState, SystemState};
use super::view::{hertz, pixels, watt_hours};
use crate::format::{bytes, percent};

pub const TITLE: &str = "Overview";
pub const LOADING: &str = "Loading...";
pub const FAILED: &str = "Couldn't read this section.";
const UNNAMED: &str = "This PC";
/// A tile lists this many devices and counts the rest.
const LISTED: usize = 3;
/// In the order of the grid.
pub const TILES: [SectionId; 8] = [
    SectionId::Processor,
    SectionId::Memory,
    SectionId::Graphics,
    SectionId::Storage,
    SectionId::Displays,
    SectionId::Network,
    SectionId::Battery,
    SectionId::ProblemDevices,
];

#[derive(Clone, Debug, PartialEq)]
pub enum TileContent {
    Facts {
        lines: Vec<String>,
        details: Vec<String>,
        warning: bool,
        /// A meter under the text, 0 to 1: the used share of the system volume, or the charge.
        used: Option<f32>,
    },
    /// Instead of the facts while the section loads or after it failed.
    State(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// The page the tile opens.
    pub id: SectionId,
    pub title: &'static str,
    pub content: TileContent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Overview {
    pub title: String,
    /// The Windows edition and version.
    pub subtitle: String,
    pub tiles: Vec<Tile>,
}

pub fn overview(state: &SystemState) -> Overview {
    let title = match state.get(SectionId::Motherboard).data() {
        Some(Section::Motherboard(info)) => {
            names::pc(info.pc_maker.as_deref().ok(), info.pc_model.as_deref().ok())
        }
        _ => None,
    };
    let subtitle = match state.get(SectionId::Windows) {
        SectionState::Failed(_) => FAILED.to_owned(),
        current => match current.data() {
            Some(Section::Windows(info)) => windows(info),
            _ => LOADING.to_owned(),
        },
    };
    Overview {
        title: title.unwrap_or_else(|| UNNAMED.to_owned()),
        subtitle,
        tiles: TILES.into_iter().filter_map(|id| tile(state, id)).collect(),
    }
}

fn windows(info: &WindowsInfo) -> String {
    let edition = info
        .edition
        .clone()
        .unwrap_or_else(|_| "Windows".to_owned());
    match &info.version {
        Ok(version) => format!("{edition}, version {version}"),
        Err(_) => edition,
    }
}

/// `None` for a tile that has nothing to say: no battery, and no problem device.
fn tile(state: &SystemState, id: SectionId) -> Option<Tile> {
    let current = state.get(id);
    let content = match current.data() {
        Some(section) => facts(section)?,
        // a tile that only warns does not show while there is nothing to warn about
        None if id == SectionId::ProblemDevices && !matches!(current, SectionState::Failed(_)) => {
            return None;
        }
        None if matches!(current, SectionState::Failed(_)) => TileContent::State(FAILED),
        None => TileContent::State(LOADING),
    };
    let title = match id {
        SectionId::Displays => "Display",
        other => other.title(),
    };
    Some(Tile { id, title, content })
}

fn facts(section: &Section) -> Option<TileContent> {
    let (lines, details) = match section {
        Section::Processor(info) => processor(info),
        Section::Memory(info) => memory(info),
        Section::Graphics(info) => graphics(info),
        Section::Storage(info) => storage(info),
        Section::Displays(info) => displays(info),
        Section::Network(info) => network(info),
        Section::Battery(info) if info.batteries.is_empty() => return None,
        Section::Battery(info) => battery(info),
        Section::ProblemDevices(info) if info.devices.is_empty() => return None,
        Section::ProblemDevices(info) => problems(info),
        _ => return None,
    };
    Some(TileContent::Facts {
        lines: kept(lines),
        details: kept(details),
        warning: matches!(section, Section::ProblemDevices(_)),
        used: meter(section),
    })
}

fn meter(section: &Section) -> Option<f32> {
    let share = match section {
        Section::Storage(info) => {
            let volume = info
                .disks
                .iter()
                .flat_map(|disk| &disk.volumes)
                .find(|volume| volume.system)?;
            let (free, total) = (volume.free.ok()?, volume.total.ok()?);
            (total > 0).then(|| total.saturating_sub(free) as f64 / total as f64)? as f32
        }
        Section::Battery(info) => info.charge_percent.ok()? / 100.0,
        _ => return None,
    };
    Some(share.clamp(0.0, 1.0))
}

/// Without empty entries, and at most [`LISTED`] with a count of the rest.
fn kept(mut all: Vec<String>) -> Vec<String> {
    all.retain(|line| !line.is_empty());
    if all.len() > LISTED {
        let rest = all.len() - (LISTED - 1);
        all.truncate(LISTED - 1);
        all.push(format!("and {rest} more"));
    }
    all
}

type Facts = (Vec<String>, Vec<String>);

fn joined(parts: impl IntoIterator<Item = String>, by: &str) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(by)
}

fn counted(count: u32, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

fn processor(info: &ProcessorInfo) -> Facts {
    let name = info.name.as_deref().map(names::device).unwrap_or_default();
    let counts = [
        info.cores.map(|n| counted(n, "core")).unwrap_or_default(),
        info.logical_processors
            .map(|n| counted(n, "thread"))
            .unwrap_or_default(),
    ];
    (vec![name], vec![joined(counts, ", ")])
}

fn memory(info: &MemoryInfo) -> Facts {
    let slots = info.slots.as_deref().unwrap_or_default();
    let first = slots.first();
    let size = info.total.map(bytes).unwrap_or_default();
    let kind = first.and_then(|slot| slot.kind.clone().ok());
    let used = match info.free_slots {
        Ok(0) if !slots.is_empty() => counted(slots.len() as u32, "slot"),
        Ok(free) if !slots.is_empty() => format!(
            "{} of {} slots used",
            slots.len(),
            slots.len() + free as usize
        ),
        _ => String::new(),
    };
    let speed = first
        .and_then(|slot| slot.speed_mts.ok())
        .map(|speed| format!("{speed} MT/s"));
    (
        vec![joined([size, kind.unwrap_or_default()], " ")],
        vec![joined([used, speed.unwrap_or_default()], ", ")],
    )
}

fn graphics(info: &GraphicsInfo) -> Facts {
    let lines = info.adapters.iter().map(|adapter| {
        let memory = adapter.dedicated_memory.map(bytes).unwrap_or_default();
        joined([names::device(&adapter.name), memory], " · ")
    });
    (lines.collect(), Vec::new())
}

fn storage(info: &StorageInfo) -> Facts {
    let lines = info.disks.iter().map(|disk| {
        let kind = match disk.kind {
            Ok(DiskKind::Ssd) => "SSD",
            Ok(DiskKind::Hdd) => "HDD",
            Err(_) => "",
        };
        let size = disk.size.map(bytes).unwrap_or_default();
        let size = joined([size, kind.to_owned()], " ");
        joined([disk.model.clone().unwrap_or_default(), size], " · ")
    });
    let mut details: Vec<String> = info
        .disks
        .iter()
        .flat_map(|disk| &disk.volumes)
        .filter(|volume| volume.system)
        .filter_map(|volume| {
            let (free, total) = (volume.free.ok()?, volume.total.ok()?);
            Some(format!(
                "{}: {} free of {}",
                volume.letter,
                bytes(free),
                bytes(total)
            ))
        })
        .collect();
    let troubled = info
        .disks
        .iter()
        .any(|disk| matches!(disk.health, Ok(DiskHealth::Warning | DiskHealth::Unhealthy)));
    if troubled {
        details.push("Check disk health".to_owned());
    }
    (lines.collect(), details)
}

fn displays(info: &DisplaysInfo) -> Facts {
    let lines = info.displays.iter().map(|display| {
        let size = display.resolution.map(pixels).unwrap_or_default();
        let rate = display.refresh_hz.map(hertz).unwrap_or_default();
        joined([size, rate], ", ")
    });
    let details = info.displays.iter().map(|display| {
        let size = display.size_inches.map(|inches| format!("{inches:.1} in"));
        let scale = display
            .scale_percent
            .map(|scale| format!("{scale} % scale"));
        joined([size.unwrap_or_default(), scale.unwrap_or_default()], ", ")
    });
    let details = joined(details, " · ");
    (lines.collect(), vec![details])
}

fn network(info: &NetworkInfo) -> Facts {
    let connected: Vec<&NetworkAdapter> = info
        .adapters
        .iter()
        .filter(|adapter| adapter.state == Ok(LinkState::Connected))
        .collect();
    if connected.is_empty() {
        return (vec!["Not connected".to_owned()], Vec::new());
    }
    let details = connected.iter().map(|adapter| {
        let kind = match adapter.kind {
            NetworkKind::Ethernet => "Ethernet",
            NetworkKind::WiFi => "Wi-Fi",
            NetworkKind::Other => "",
        };
        let speed = adapter
            .link_speed_bps
            .map(|bits| crate::format::bits_per_second(bits as f64));
        joined([kind.to_owned(), speed.unwrap_or_default()], ", ")
    });
    let details = joined(details, " · ");
    let lines = connected.iter().map(|a| names::device(&a.description));
    (lines.collect(), vec![details])
}

fn battery(info: &BatteryInfo) -> Facts {
    let charge = info.charge_percent.map(percent).unwrap_or_default();
    let power = match info.power {
        Ok(BatteryPower::OnBattery) => "on battery",
        Ok(BatteryPower::Charging) => "charging",
        Ok(BatteryPower::PluggedIn) => "plugged in",
        Err(_) => "",
    };
    let details = info.batteries.iter().map(|battery| {
        let health = battery
            .wear_percent
            .map(|wear| format!("Health {}", percent(100.0 - wear)));
        let full = battery
            .full_mwh
            .map(|full| format!("{} when full", watt_hours(full)));
        joined([health.unwrap_or_default(), full.unwrap_or_default()], ", ")
    });
    (
        vec![joined([charge, power.to_owned()], ", ")],
        details.collect(),
    )
}

fn problems(info: &ProblemDevicesInfo) -> Facts {
    let count = info.devices.len();
    let line = if count == 1 {
        "1 device has a problem".to_owned()
    } else {
        format!("{count} devices have a problem")
    };
    let names = info.devices.iter().map(|device| device.name.clone());
    (vec![line], vec![joined(names, ", ")])
}

#[cfg(test)]
mod tests;
