//! The Win32 side: one record per active display path.

use tt_core::perf::system::{Resolution, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

/// `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2`, Windows 11 24H2; not in the metadata.
const COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`.
#[repr(C)]
#[derive(Default)]
struct ColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    bits: u32,
    encoding: i32,
    bits_per_channel: u32,
    active_mode: i32,
}

/// No `Debug`: the device path ends in the monitor's instance id.
pub(super) struct Path {
    /// The GDI name of the desktop area, as `\\.\DISPLAY1`.
    pub(super) output: String,
    pub(super) device_path: String,
    pub(super) name: Option<String>,
    pub(super) technology: i32,
    pub(super) resolution: Reading<Resolution>,
    pub(super) refresh_hz: Reading<f32>,
    /// The colour bits, the active colour mode and the bits per channel; older builds do not
    /// tell.
    pub(super) color: Reading<(u32, i32, u32)>,
    /// The LUID of the adapter that drives it.
    pub(super) adapter: u64,
    /// Whether it is the one at the origin of the desktop.
    pub(super) primary: bool,
}

fn failed(code: u32) -> SystemError {
    SystemError::Windows(code as i32)
}

pub(super) fn active() -> Result<Vec<Path>, SystemError> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: valid out pointers.
    let status =
        unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
    if status != ERROR_SUCCESS {
        return Err(failed(status.0));
    }
    let mut path_list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode_list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    // SAFETY: each array holds the number of elements passed with it.
    let status = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_list.as_mut_ptr(),
            &mut modes,
            mode_list.as_mut_ptr(),
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(failed(status.0));
    }
    mode_list.truncate(modes as usize);
    Ok(path_list
        .iter()
        .take(paths as usize)
        .map(|path| describe(path, &mode_list))
        .collect())
}

fn header<T>(
    kind: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size_of::<T>() as u32,
        adapterId: adapter,
        id,
    }
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn describe(path: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Path {
    let (source, target) = (&path.sourceInfo, &path.targetInfo);
    let mut gdi = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            source.adapterId,
            source.id,
        ),
        ..Default::default()
    };
    // SAFETY: the header announces the struct it starts.
    let _ = unsafe { DisplayConfigGetDeviceInfo(&mut gdi.header) };
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
            DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            target.adapterId,
            target.id,
        ),
        ..Default::default()
    };
    // SAFETY: as above. A failure leaves the zeroed, empty names.
    let _ = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    let mut color = ColorInfo {
        header: header::<ColorInfo>(COLOR_INFO_2, target.adapterId, target.id),
        ..Default::default()
    };
    // SAFETY: as above; builds without this type answer with an error.
    let told = unsafe { DisplayConfigGetDeviceInfo(&mut color.header) } == 0;
    // SAFETY: without the virtual-mode flag the union holds the mode index.
    let index = unsafe { source.Anonymous.modeInfoIdx } as usize;
    let mode = modes
        .get(index)
        .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
        // SAFETY: the type says the union holds a source mode.
        .map(|m| unsafe { m.Anonymous.sourceMode });
    let resolution = mode
        .map(|mode| Resolution {
            width: mode.width,
            height: mode.height,
        })
        .ok_or(Unavailable::NotReported);
    let primary = mode.is_some_and(|m| m.position.x == 0 && m.position.y == 0);
    let rate = target.refreshRate;
    Path {
        output: text(&gdi.viewGdiDeviceName),
        device_path: text(&name.monitorDevicePath),
        name: Some(text(&name.monitorFriendlyDeviceName)).filter(|n| !n.is_empty()),
        technology: target.outputTechnology.0,
        resolution,
        refresh_hz: (rate.Denominator != 0 && rate.Numerator != 0)
            .then(|| rate.Numerator as f32 / rate.Denominator as f32)
            .ok_or(Unavailable::NotReported),
        color: told
            .then_some((color.bits, color.active_mode, color.bits_per_channel))
            .ok_or(Unavailable::NotReported),
        adapter: u64::from(source.adapterId.LowPart)
            | u64::from(source.adapterId.HighPart as u32) << 32,
        primary,
    }
}
