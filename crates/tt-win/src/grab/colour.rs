//! Whether a monitor is in HDR mode, and how bright it shows standard white.

use tt_core::capture::Point;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, POINT};
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::core::Interface;

use super::{DpiAware, GrabError};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorColour {
    /// The output's colour space is PQ.
    pub hdr: bool,
    /// The SDR white level in scRGB units (1.0 = 80 nits); 1.0 when Windows tells none.
    pub sdr_white: f32,
}

/// Read afresh on every call: the user can switch HDR at any time.
pub fn monitor_colour(at: Point) -> Result<MonitorColour, GrabError> {
    let _dpi = DpiAware::enter();
    // SAFETY: no preconditions.
    let monitor = unsafe { MonitorFromPoint(POINT { x: at.x, y: at.y }, MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return Err(GrabError::Empty);
    }
    let output = output_of(monitor)?;
    Ok(match output {
        Some((true, name)) => MonitorColour {
            hdr: true,
            sdr_white: white_scale(sdr_white_level(&name)),
        },
        _ => MonitorColour {
            hdr: false,
            sdr_white: 1.0,
        },
    })
}

/// Windows gives the level as a multiple of 80 nits, times 1000.
pub(super) fn white_scale(level: Option<u32>) -> f32 {
    level.filter(|&l| l > 0).map_or(1.0, |l| l as f32 / 1000.0)
}

/// Whether the DXGI output of `monitor` is in PQ, and its device name. `None` for a monitor
/// DXGI does not list (some remote sessions), which is then treated as SDR.
fn output_of(monitor: HMONITOR) -> Result<Option<(bool, [u16; 32])>, GrabError> {
    // SAFETY: creating a factory has no preconditions.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    // SAFETY: the enumerations end with an error at the first index past the end.
    for adapter in (0..).map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok()) {
        // SAFETY: as above.
        for output in (0..).map_while(|i| unsafe { adapter.EnumOutputs(i) }.ok()) {
            // Before Windows 10 1703 there is no HDR to report.
            let Ok(output) = output.cast::<IDXGIOutput6>() else {
                continue;
            };
            // SAFETY: a live output.
            let description = unsafe { output.GetDesc1() }?;
            if description.Monitor == monitor {
                let hdr = description.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
                return Ok(Some((hdr, description.DeviceName)));
            }
        }
    }
    Ok(None)
}

/// The level of the first display that shows the adapter output `name` (`\\.\DISPLAY1`).
fn sdr_white_level(name: &[u16; 32]) -> Option<u32> {
    let (mut path_count, mut mode_count) = (0, 0);
    // SAFETY: valid out pointers.
    let sized = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if sized != ERROR_SUCCESS {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    // SAFETY: the buffers have the sizes passed with them.
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if queried != ERROR_SUCCESS {
        return None;
    }
    paths.truncate(path_count as usize);
    let until_nul =
        |units: &[u16; 32]| -> Vec<u16> { units.iter().copied().take_while(|&u| u != 0).collect() };
    paths.iter().find_map(|path| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: the header announces the structure it starts.
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0
            || until_nul(&source.viewGdiDeviceName) != until_nul(name)
        {
            return None;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: as above.
        (unsafe { DisplayConfigGetDeviceInfo(&mut white.header) } == 0)
            .then_some(white.SDRWhiteLevel)
    })
}
