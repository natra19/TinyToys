//! Which driver runs a disk's controller. Temperature and health queries reach that driver,
//! and vendor ones (RAID, Intel VMD) are reported to hang or crash on them, so only the
//! drivers Microsoft ships are asked unless the user allows the others.

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_InstanceId, DEVPKEY_Device_Service, DEVPROPTYPE,
};
use windows::Win32::System::Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER};
use windows::core::PCWSTR;

use tt_core::perf::Unavailable;

use super::{devnode, ioctl};
use crate::wipe::wipe;

/// NVMe, SATA (AHCI) and the two USB storage drivers.
const MICROSOFT: [&str; 4] = ["stornvme", "storahci", "usbstor", "uaspstor"];

/// What runs the controller of a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Driver {
    Microsoft,
    /// Identified, and not one of those.
    Vendor,
    Unknown,
}

fn classify(service: Option<&str>) -> Driver {
    match service {
        Some(name) if MICROSOFT.iter().any(|m| m.eq_ignore_ascii_case(name)) => Driver::Microsoft,
        Some(_) => Driver::Vendor,
        None => Driver::Unknown,
    }
}

/// Whether temperature and health queries may be sent; else why not. `vendor_allowed` is the
/// user's setting.
pub(crate) fn may_ask(driver: Driver, vendor_allowed: bool) -> Result<(), Unavailable> {
    match driver {
        Driver::Microsoft => Ok(()),
        Driver::Vendor if vendor_allowed => Ok(()),
        Driver::Vendor => Err(Unavailable::DiskDriver),
        Driver::Unknown => Err(Unavailable::DiskDriverUnknown),
    }
}

/// The driver of the controller of the disk `number`.
pub(crate) fn of(number: u32) -> Driver {
    classify(controller_service(number).as_deref())
}

/// The service of the parent of the disk's device node.
fn controller_service(number: u32) -> Option<String> {
    let mut interfaces = disk_interfaces()?;
    let found = interfaces
        .split(|&u| u == 0)
        .filter(|path| !path.is_empty())
        .find(|path| disk_number(path) == Some(number))
        .and_then(disk_node);
    // interface paths hold serial numbers
    wipe(&mut interfaces);
    let mut parent = 0u32;
    // SAFETY: a valid out pointer and a located device node.
    let status = unsafe { CM_Get_Parent(&mut parent, found?, 0) };
    if status != CR_SUCCESS {
        return None;
    }
    devnode::string(parent, &DEVPKEY_Device_Service)
}

/// The paths of the present disks, each NUL-terminated.
fn disk_interfaces() -> Option<Vec<u16>> {
    let class = &GUID_DEVINTERFACE_DISK;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut length = 0u32;
    // SAFETY: valid pointers; a null device id means all devices.
    let status =
        unsafe { CM_Get_Device_Interface_List_SizeW(&mut length, class, PCWSTR::null(), flags) };
    if status != CR_SUCCESS {
        return None;
    }
    let mut paths = vec![0u16; length as usize];
    // SAFETY: the buffer is passed as a slice with its length.
    let status = unsafe { CM_Get_Device_Interface_ListW(class, PCWSTR::null(), &mut paths, flags) };
    // A disk that arrived between the calls makes this fail: then nothing is asked.
    (status == CR_SUCCESS).then_some(paths)
}

/// `path` comes without its NUL.
fn disk_number(path: &[u16]) -> Option<u32> {
    let mut terminated: Vec<u16> = path.iter().copied().chain([0]).collect();
    let device = ioctl::open(&terminated, 0);
    wipe(&mut terminated);
    // STORAGE_DEVICE_NUMBER: type, number, partition. The code needs no access rights.
    let mut reply = [0u8; 12];
    let written = ioctl::control(
        &device.ok()?,
        IOCTL_STORAGE_GET_DEVICE_NUMBER,
        &[],
        &mut reply,
    );
    ioctl::u32_at(&reply[..written.ok()?], 4)
}

/// The device node behind an interface path.
fn disk_node(path: &[u16]) -> Option<u32> {
    let mut terminated: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut kind = DEVPROPTYPE::default();
    let mut buffer = [0u8; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: a NUL-terminated path; the buffer is passed with its size.
    let status = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(terminated.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    wipe(&mut terminated);
    let mut id: Vec<u16> = buffer
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&u| u != 0)
        .collect();
    wipe(&mut buffer);
    let node = (status == CR_SUCCESS)
        .then(|| devnode::locate(&id))
        .flatten();
    wipe(&mut id);
    node
}

#[cfg(test)]
mod tests;
