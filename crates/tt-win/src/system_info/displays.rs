//! The active displays, from `QueryDisplayConfig`, the EDID in the registry and the monitor DPI.
//!
//! The monitor's device path ends in its instance id: it is only used to find the EDID and is
//! never kept. `QueryDisplayConfig` reads the display configuration Windows already holds; it is
//! the call `perf/gpu` also makes, once per opening of the tab here.

mod config;

use std::collections::HashMap;

use tt_core::perf::system::{Display, DisplaysInfo, Hdr, SystemError};
use tt_core::perf::{Reading, Unavailable};

use super::{edid, hklm};
use crate::wipe::wipe;

/// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY` values.
const INDIRECT_VIRTUAL: i32 = 17;
/// `DISPLAYCONFIG_ADVANCED_COLOR_MODE_HDR`.
const HDR_MODE: i32 = 2;
/// The `highDynamicRangeSupported` and `highDynamicRangeUserEnabled` bits.
const HDR_SUPPORTED: u32 = 1 << 4;
const HDR_ENABLED: u32 = 1 << 5;
const DEFAULT_DPI: u32 = 96;

pub(super) fn read() -> Result<DisplaysInfo, SystemError> {
    let dpi: HashMap<String, u32> = crate::monitors::output_dpi();
    let displays = config::active()?
        .iter()
        .filter(|path| path.technology != INDIRECT_VIRTUAL)
        .map(|path| {
            let edid = panel(&path.device_path);
            let edid = edid.as_ref();
            Display {
                name: edid
                    .and_then(|e| e.name.clone())
                    .or_else(|| path.name.clone())
                    .ok_or(Unavailable::NotReported),
                size_inches: edid
                    .and_then(|e| e.size_inches)
                    .ok_or(Unavailable::NotReported),
                resolution: path.resolution,
                refresh_hz: path.refresh_hz,
                scale_percent: dpi
                    .get(&path.output)
                    .map(|&dpi| scale(dpi))
                    .ok_or(Unavailable::NotReported),
                hdr: path.color.map(|(bits, mode, _)| hdr(bits, mode)),
                connection: connection(path.technology),
                color_depth_bits: path.color.and_then(|(.., depth)| {
                    (depth > 0).then_some(depth).ok_or(Unavailable::NotReported)
                }),
                primary: path.primary,
            }
        })
        .collect();
    Ok(DisplaysInfo { displays })
}

/// The LUID of the driving adapter and the model name of every active display.
pub(super) fn by_adapter() -> Vec<(u64, String)> {
    let Ok(paths) = config::active() else {
        return Vec::new();
    };
    paths
        .iter()
        .filter(|path| path.technology != INDIRECT_VIRTUAL)
        .map(|path| {
            let name = panel(&path.device_path)
                .and_then(|e| e.name)
                .or_else(|| path.name.clone())
                .unwrap_or_else(|| match connection(path.technology) {
                    Ok(kind) => format!("{kind} display"),
                    Err(_) => "Display".to_owned(),
                });
            (path.adapter, name)
        })
        .collect()
}

fn scale(dpi: u32) -> u32 {
    (dpi * 100 + DEFAULT_DPI / 2) / DEFAULT_DPI
}

/// `On` is the user's switch, as Settings shows it, or HDR as the active mode. With the switch
/// on, policy can still keep the active mode elsewhere; that is shown as `On` too.
fn hdr(bits: u32, mode: i32) -> Hdr {
    if bits & HDR_SUPPORTED == 0 {
        Hdr::Unsupported
    } else if mode == HDR_MODE || bits & HDR_ENABLED != 0 {
        Hdr::On
    } else {
        Hdr::Off
    }
}

fn connection(technology: i32) -> Reading<String> {
    let name = match technology {
        0 => "VGA",
        1 => "S-Video",
        2 => "Composite",
        3 => "Component",
        4 => "DVI",
        5 => "HDMI",
        6 | 11 | 13 | i32::MIN => "Built-in",
        8 => "D-Terminal",
        9 => "SDI",
        10 | 18 => "DisplayPort",
        12 => "UDI",
        15 => "Wireless",
        16 => "Indirect (wired)",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}

/// The registry key of the monitor an interface path names:
/// `\\?\DISPLAY#<model>#<instance>#{class}` is `Enum\DISPLAY\<model>\<instance>`.
fn enum_key(device_path: &str) -> Option<String> {
    let mut parts = device_path.strip_prefix(r"\\?\")?.split('#');
    let (bus, model, instance) = (parts.next()?, parts.next()?, parts.next()?);
    let safe = |part: &str| !part.is_empty() && !part.contains('\\');
    (bus.eq_ignore_ascii_case("DISPLAY") && safe(model) && safe(instance)).then(|| {
        format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters")
    })
}

/// The EDID block holds the serial number: it is zeroed once parsed.
fn panel(device_path: &str) -> Option<edid::Edid> {
    let mut raw = hklm::binary(&enum_key(device_path)?, "EDID").ok()?;
    let parsed = edid::parse(&raw);
    wipe(&mut raw);
    parsed
}

#[cfg(test)]
mod tests;
