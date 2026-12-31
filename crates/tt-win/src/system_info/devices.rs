//! Cameras, Bluetooth and problem devices from the present device nodes. An instance id is
//! used to open a node and to tell its kind, and goes no further.

use tt_core::perf::system::{
    BluetoothAdapter, BluetoothInfo, Camera, CamerasInfo, PairedDevice, ProblemDevice,
    ProblemDevicesInfo, SystemError,
};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_Get_DevNode_Status, CM_PROB, CR_SUCCESS, DN_HAS_PROBLEM,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion,
    DEVPKEY_Device_FriendlyName, DEVPKEY_Device_Service,
};
use windows::core::{PCWSTR, w};

use crate::perf::devnode;

const CAMERA_CLASS: PCWSTR = w!("{ca3e7ab9-b4c3-4ae6-8251-579ef933890f}");
/// Old webcams, but also scanners.
const IMAGE_CLASS: PCWSTR = w!("{6bdd1fc6-810f-11d0-bec7-08002be2092f}");
const BLUETOOTH_CLASS: PCWSTR = w!("{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}");
/// Not problems for the user: the device is going away or Windows is (will be removed, not
/// connected, shutting down, held for eject).
const TRANSIENT_PROBLEMS: [u32; 4] = [21, 45, 46, 47];

/// A device a program creates. Its creator words the description, which may then name a
/// person or a phone, so it is not used.
fn software(instance_id: &[u16]) -> bool {
    String::from_utf16_lossy(instance_id)
        .to_ascii_uppercase()
        .starts_with(r"SWD\")
}

fn ids(class: Option<PCWSTR>) -> Result<devnode::Ids, SystemError> {
    devnode::present(class).map_err(|code| SystemError::Windows(code as i32))
}

pub(super) fn cameras() -> Result<CamerasInfo, SystemError> {
    let mut cameras: Vec<_> = ids(Some(CAMERA_CLASS))?
        .iter()
        .filter_map(|id| Some(camera(devnode::locate(id)?, software(id))))
        .collect();
    let webcams = ids(Some(IMAGE_CLASS))?
        .iter()
        .filter_map(|id| Some((devnode::locate(id)?, software(id))))
        .filter(|&(node, _)| video(devnode::string(node, &DEVPKEY_Device_Service).as_deref()))
        .map(|(node, software)| camera(node, software))
        .collect::<Vec<_>>();
    cameras.extend(webcams);
    Ok(CamerasInfo { cameras })
}

/// The USB video class driver: a camera, whatever its setup class.
fn video(service: Option<&str>) -> bool {
    service.is_some_and(|s| s.eq_ignore_ascii_case("usbvideo"))
}

fn camera(node: u32, software: bool) -> Camera {
    let provider = devnode::string(node, &DEVPKEY_Device_DriverProvider);
    let version = devnode::string(node, &DEVPKEY_Device_DriverVersion);
    Camera {
        name: shown_name(software, "Software camera", || description(node))
            .unwrap_or_else(|| "Camera".to_owned()),
        driver: driver(provider, version),
    }
}

fn driver(provider: Option<String>, version: Option<String>) -> Reading<String> {
    let version = version.ok_or(Unavailable::NotReported)?;
    Ok(match provider {
        Some(provider) => format!("{provider} {version}"),
        None => version,
    })
}

/// The description, or `generic` for a software device.
fn shown_name(
    software: bool,
    generic: &str,
    description: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if software {
        Some(generic.to_owned())
    } else {
        description()
    }
}

fn description(node: u32) -> Option<String> {
    devnode::string(node, &DEVPKEY_Device_DeviceDesc)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bluetooth {
    Adapter,
    Paired,
    /// A service or an enumerator of Windows.
    Other,
}

/// What a node of the Bluetooth class is, from the enumerator part of its instance id.
fn bluetooth_kind(instance_id: &str) -> Bluetooth {
    let id = instance_id.to_ascii_uppercase();
    if id.starts_with(r"BTHENUM\DEV_") || id.starts_with(r"BTHLE\DEV_") {
        Bluetooth::Paired
    } else if id.starts_with("BTH") || id.starts_with(r"SWD\") {
        Bluetooth::Other
    } else {
        // The radio hangs on a hardware bus: USB, PCI, ACPI, UART.
        Bluetooth::Adapter
    }
}

pub(super) fn bluetooth() -> Result<BluetoothInfo, SystemError> {
    let mut adapters = Vec::new();
    let mut paired = Vec::new();
    for id in ids(Some(BLUETOOTH_CLASS))?.iter() {
        let kind = bluetooth_kind(&String::from_utf16_lossy(id));
        if kind == Bluetooth::Other {
            continue;
        }
        let Some(node) = devnode::locate(id) else {
            continue;
        };
        if kind == Bluetooth::Adapter {
            adapters.push(BluetoothAdapter {
                name: description(node).unwrap_or_else(|| "Bluetooth adapter".to_owned()),
            });
        } else {
            // The description is generic; the friendly name is the device's own.
            let name =
                devnode::string(node, &DEVPKEY_Device_FriendlyName).or_else(|| description(node));
            paired.extend(name);
        }
    }
    Ok(BluetoothInfo {
        adapters,
        paired: Ok(distinct(paired)),
    })
}

/// A dual-mode device has a classic and a low energy node with one name.
fn distinct(mut names: Vec<String>) -> Vec<PairedDevice> {
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .map(|name| PairedDevice { name })
        .collect()
}

/// The problem code to show, if any. A disabled device (22) is shown: it does not work,
/// and the user may not know.
fn shown_problem(status: u32, problem: u32) -> Option<u32> {
    let has = status & DN_HAS_PROBLEM.0 != 0;
    (has && problem != 0 && !TRANSIENT_PROBLEMS.contains(&problem)).then_some(problem)
}

fn problem(node: u32) -> Option<u32> {
    let mut status = CM_DEVNODE_STATUS_FLAGS::default();
    let mut problem = CM_PROB::default();
    // SAFETY: a located node and valid out pointers.
    let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    (result == CR_SUCCESS)
        .then(|| shown_problem(status.0, problem.0))
        .flatten()
}

pub(super) fn problem_devices() -> Result<ProblemDevicesInfo, SystemError> {
    let devices = ids(None)?
        .iter()
        .filter_map(|id| {
            let node = devnode::locate(id)?;
            let code = problem(node)?;
            let name = shown_name(software(id), "Software device", || description(node))
                .unwrap_or_else(|| "Unknown device".to_owned());
            Some(ProblemDevice { name, code })
        })
        .collect();
    Ok(ProblemDevicesInfo { devices })
}

#[cfg(test)]
mod tests;
