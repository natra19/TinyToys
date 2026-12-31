//! Display adapters from their device nodes and registry keys. No driver is opened.

use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Open_DevNode_Key, CM_REGISTRY_SOFTWARE, CR_SUCCESS, RegDisposition_OpenExisting,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Address, DEVPKEY_Device_BusNumber, DEVPKEY_Device_DeviceDesc,
    DEVPKEY_Device_DriverVersion, DEVPKEY_Device_PowerData,
};
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_SUCCESS};
use windows::Win32::System::Power::{CM_POWER_DATA, PowerDeviceD0};
use windows::Win32::System::Registry::{HKEY, KEY_QUERY_VALUE, RegCloseKey, RegQueryValueExW};
use windows::core::{GUID, PCWSTR, w};

use super::nvml;
use super::policy::{PowerSource, Target};
use crate::perf::devnode::{self, property, text};

/// GUID_DEVCLASS_DISPLAY in the string form the list filter takes.
const DISPLAY_CLASS: PCWSTR = w!("{4d36e968-e325-11ce-bfc1-08002be10318}");
/// Not in the SDK headers; WDDM display devices carry it. Without it no vendor is asked.
const LUID_KEY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x60b193cb_5276_4d0f_96fc_f173abad3ec6),
    pid: 2,
};
const NVIDIA: &str = "VEN_10DE";

pub(crate) struct Adapter {
    pub(crate) target: Target,
    pub(crate) name: String,
    pub(crate) dedicated_total: Reading<u64>,
}

/// Real hardware only: virtual and software adapters are enumerated elsewhere.
fn physical(instance_id: &str) -> bool {
    let bus = instance_id.split('\\').next().unwrap_or("");
    bus.eq_ignore_ascii_case("PCI") || bus.eq_ignore_ascii_case("ACPI")
}

fn number(devnode: u32, key: &DEVPROPKEY) -> Option<u32> {
    Some(u32::from_le_bytes(property(devnode, key)?.try_into().ok()?))
}

/// `HardwareInformation.qwMemorySize` of the driver's key.
fn dedicated_total(devnode: u32) -> Option<u64> {
    let mut key = HKEY::default();
    // SAFETY: a located devnode and a valid out pointer.
    let status = unsafe {
        CM_Open_DevNode_Key(
            devnode,
            KEY_QUERY_VALUE.0,
            0,
            RegDisposition_OpenExisting,
            &mut key,
            CM_REGISTRY_SOFTWARE,
        )
    };
    if status != CR_SUCCESS {
        return None;
    }
    let mut value = 0u64;
    let mut size = size_of::<u64>() as u32;
    // SAFETY: an open key; the buffer is passed with its size.
    let status = unsafe {
        RegQueryValueExW(
            key,
            w!("HardwareInformation.qwMemorySize"),
            None,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    // SAFETY: the key was opened above. Nothing to do on failure.
    let _ = unsafe { RegCloseKey(key) };
    (status == ERROR_SUCCESS && value != 0).then_some(value)
}

fn adapter(instance_id: &[u16]) -> Option<Adapter> {
    let id = String::from_utf16_lossy(instance_id).to_ascii_uppercase();
    if !physical(&id) {
        return None;
    }
    let devnode = devnode::locate(instance_id)?;
    let luid = property(devnode, &LUID_KEY)
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes);
    // The address of a PCI device is `device << 16 | function`.
    let pci = number(devnode, &DEVPKEY_Device_BusNumber)
        .zip(number(devnode, &DEVPKEY_Device_Address))
        .filter(|_| id.starts_with("PCI"))
        .map(|(bus, address)| (bus, address >> 16));
    let nvidia = id.contains(NVIDIA);
    // read from the device tree, before anything of the vendor's is loaded
    let no_nvml =
        nvidia && nvml::blocked(devnode::string(devnode, &DEVPKEY_Device_DriverVersion).as_deref());
    Some(Adapter {
        target: Target {
            devnode,
            luid,
            nvidia,
            no_nvml,
            pci,
        },
        name: property(devnode, &DEVPKEY_Device_DeviceDesc)
            .map_or_else(|| "GPU".to_owned(), |b| text(&b)),
        dedicated_total: dedicated_total(devnode).ok_or(Unavailable::NotReported),
    })
}

/// The present physical display adapters, in a stable order.
pub(crate) fn list() -> Vec<Adapter> {
    let ids = match devnode::present(Some(DISPLAY_CLASS)) {
        Ok(ids) => ids,
        Err(code) => {
            tracing::warn!(source = "display adapters", code, "not listed");
            return Vec::new();
        }
    };
    let mut out: Vec<_> = ids.iter().map(Vec::as_slice).filter_map(adapter).collect();
    out.sort_by_key(|a| a.target.pci);
    out
}

/// The power states Windows keeps for its devices; reading one wakes nothing.
pub(super) struct DevNodes;

impl PowerSource for DevNodes {
    fn in_d0(&mut self, devnode: u32) -> Option<bool> {
        let bytes = property(devnode, &DEVPKEY_Device_PowerData)?;
        if bytes.len() < size_of::<CM_POWER_DATA>() {
            return None;
        }
        // SAFETY: the length was checked; the struct is plain data.
        let data = unsafe { bytes.as_ptr().cast::<CM_POWER_DATA>().read_unaligned() };
        Some(data.PD_MostRecentPowerState == PowerDeviceD0)
    }
}

#[cfg(test)]
mod tests;
