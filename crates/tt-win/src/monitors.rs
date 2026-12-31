//! The connected monitors, each with an identity that survives restarts and replugging.

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY,
};
use windows::core::{BOOL, PCWSTR};

use crate::window_style::{Monitor, Rect};

#[derive(Debug, Clone)]
pub struct Display {
    /// The monitor's device interface path; the adapter output name (`\\.\DISPLAY1`)
    /// where Windows reports none, as in some remote sessions.
    pub id: String,
    pub monitor: Monitor,
    pub primary: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum MonitorError {
    #[error("no monitor could be listed")]
    None,
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector `displays` passes to the enumeration that calls this.
    let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
    list.push(monitor);
    true.into()
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn interface_path(adapter_output: &[u16; 32]) -> Option<String> {
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: the name is the NUL-terminated array Windows filled; `device` has its size set.
    let found = unsafe {
        EnumDisplayDevicesW(
            PCWSTR(adapter_output.as_ptr()),
            0,
            &mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    };
    found
        .as_bool()
        .then(|| text(&device.DeviceID))
        .filter(|path| !path.is_empty())
}

/// The monitor's information and effective DPI.
fn measure(handle: HMONITOR) -> Option<(MONITORINFOEXW, u32)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut dpi, mut dpi_y) = (0, 0);
    // SAFETY: `cbSize` announces the extended structure; a stale handle fails.
    unsafe {
        GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>())
            .ok()
            .ok()?;
        GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).ok()?;
    }
    Some((info, dpi))
}

pub(crate) fn describe(handle: HMONITOR) -> Option<Display> {
    let (info, dpi) = measure(handle)?;
    let rect = |r: RECT| Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    };
    Some(Display {
        id: interface_path(&info.szDevice).unwrap_or_else(|| text(&info.szDevice)),
        monitor: Monitor {
            work: rect(info.monitorInfo.rcWork),
            bounds: rect(info.monitorInfo.rcMonitor),
            dpi,
        },
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn handles() -> Vec<HMONITOR> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only runs during this call, while `handles` is alive and unaliased.
    let _ = unsafe {
        EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut handles as isize))
    };
    handles
}

/// The effective DPI of each monitor by its adapter output name (`\\.\DISPLAY1`).
pub(crate) fn output_dpi() -> std::collections::HashMap<String, u32> {
    handles()
        .into_iter()
        .filter_map(measure)
        .map(|(info, dpi)| (text(&info.szDevice), dpi))
        .collect()
}

/// Every monitor of the desktop, in physical pixels.
pub fn displays() -> Result<Vec<Display>, MonitorError> {
    let displays: Vec<Display> = handles().into_iter().filter_map(describe).collect();
    if displays.is_empty() {
        Err(MonitorError::None)
    } else {
        Ok(displays)
    }
}

#[cfg(test)]
mod tests;
