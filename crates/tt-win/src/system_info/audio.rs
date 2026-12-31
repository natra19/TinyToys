//! Active audio endpoints from Core Audio. Names and the adapter's driver come from the
//! endpoint's device node and its parent.

use tt_core::perf::system::{AudioDevice, AudioDirection, AudioInfo, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_Parent, CR_SUCCESS};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverVersion, DEVPKEY_Device_FriendlyName,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
    eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};

use crate::perf::devnode;

/// COM on this thread for as long as the value lives.
struct Com(bool);

impl Com {
    fn new() -> Self {
        // SAFETY: balanced by `drop`. A thread already in the other mode can use COM as is.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the matching call for the successful `CoInitializeEx`.
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) fn read() -> Result<AudioInfo, SystemError> {
    // Declared first, so that it is dropped after every COM object.
    let _com = Com::new();
    let devices = endpoints().map_err(|error| SystemError::Windows(error.code().0))?;
    Ok(AudioInfo { devices })
}

fn endpoints() -> windows::core::Result<Vec<AudioDevice>> {
    // SAFETY: COM is initialised on this thread.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
    let mut out = Vec::new();
    for (flow, direction) in [
        (eRender, AudioDirection::Output),
        (eCapture, AudioDirection::Input),
    ] {
        list(&enumerator, flow, direction, &mut out)?;
    }
    Ok(out)
}

fn list(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
    direction: AudioDirection,
    out: &mut Vec<AudioDevice>,
) -> windows::core::Result<()> {
    // SAFETY: a live enumerator. There may be no default device.
    let default = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }
        .ok()
        .and_then(|device| id(&device));
    // SAFETY: a live enumerator.
    let devices = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }?;
    // SAFETY: a live collection, indexed below its count.
    for index in 0..unsafe { devices.GetCount() }? {
        // SAFETY: as above.
        let device = unsafe { devices.Item(index) }?;
        let Some(id) = id(&device) else { continue };
        let is_default = default.as_ref() == Some(&id);
        out.push(endpoint(&id, direction, is_default));
    }
    Ok(())
}

/// The endpoint id; it stays in this module.
fn id(device: &IMMDevice) -> Option<Vec<u16>> {
    // SAFETY: a live device.
    let text = unsafe { device.GetId() }.ok()?;
    // SAFETY: on success a NUL-terminated string.
    let units = unsafe { text.as_wide() }.to_vec();
    // SAFETY: allocated by `GetId` for the caller and not used afterwards.
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    Some(units)
}

fn endpoint(id: &[u16], direction: AudioDirection, is_default: bool) -> AudioDevice {
    let instance: Vec<u16> = r"SWD\MMDEVAPI\"
        .encode_utf16()
        .chain(id.iter().copied())
        .collect();
    let node = devnode::locate(&instance);
    AudioDevice {
        name: node
            .and_then(|n| devnode::string(n, &DEVPKEY_Device_FriendlyName))
            .unwrap_or_else(|| "Audio device".to_owned()),
        direction,
        is_default,
        adapter_driver: node.ok_or(Unavailable::NotReported).and_then(driver),
    }
}

/// The description and driver version of the adapter the endpoint belongs to.
fn driver(endpoint: u32) -> Reading<String> {
    let mut parent = 0u32;
    // SAFETY: a located node and a valid out pointer.
    if unsafe { CM_Get_Parent(&mut parent, endpoint, 0) } != CR_SUCCESS {
        return Err(Unavailable::NotReported);
    }
    described(
        devnode::string(parent, &DEVPKEY_Device_DeviceDesc),
        devnode::string(parent, &DEVPKEY_Device_DriverVersion),
    )
}

fn described(description: Option<String>, version: Option<String>) -> Reading<String> {
    match (description, version) {
        (Some(description), Some(version)) => Ok(format!("{description} {version}")),
        (Some(text), None) => Ok(text),
        _ => Err(Unavailable::NotReported),
    }
}

#[cfg(test)]
mod tests;
