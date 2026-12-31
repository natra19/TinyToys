//! Device nodes through CfgMgr32. Instance ids often hold serial numbers or addresses: they
//! are used to open a node, never logged or returned to a caller outside `tt-win`, and zeroed
//! when dropped.

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::core::PCWSTR;

use crate::wipe::wipe;

/// Instance ids, zeroed when dropped.
pub(crate) struct Ids(Vec<Vec<u16>>);

impl std::ops::Deref for Ids {
    type Target = [Vec<u16>];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Ids {
    fn drop(&mut self) {
        for id in &mut self.0 {
            wipe(id);
        }
    }
}

/// The instance ids (without NUL) of the present devices, of one setup class (its GUID in
/// braces) or of all. The error is the `CONFIGRET` code.
pub(crate) fn present(class: Option<PCWSTR>) -> Result<Ids, u32> {
    let flags = match class {
        Some(_) => CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT,
        None => CM_GETIDLIST_FILTER_PRESENT,
    };
    let filter = class.unwrap_or(PCWSTR::null());
    // The list can grow between the two calls.
    for _ in 0..3 {
        let mut length = 0u32;
        // SAFETY: a valid out pointer and a null or NUL-terminated filter.
        let status = unsafe { CM_Get_Device_ID_List_SizeW(&mut length, filter, flags) };
        if status != CR_SUCCESS {
            return Err(status.0);
        }
        let mut ids = vec![0u16; length as usize];
        // SAFETY: the buffer is passed as a slice with its length.
        let status = unsafe { CM_Get_Device_ID_ListW(filter, &mut ids, flags) };
        if status == CR_SUCCESS {
            let split = ids
                .split(|&u| u == 0)
                .filter(|id| !id.is_empty())
                .map(<[u16]>::to_vec)
                .collect();
            wipe(&mut ids);
            return Ok(Ids(split));
        }
        wipe(&mut ids);
        if status != CR_BUFFER_SMALL {
            return Err(status.0);
        }
    }
    Err(CR_BUFFER_SMALL.0)
}

/// The node of an instance id given without NUL.
pub(crate) fn locate(instance_id: &[u16]) -> Option<u32> {
    let mut terminated: Vec<u16> = instance_id.iter().copied().chain([0]).collect();
    let mut devnode = 0u32;
    // SAFETY: a NUL-terminated instance id and a valid out pointer.
    let status = unsafe {
        CM_Locate_DevNodeW(
            &mut devnode,
            PCWSTR(terminated.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    wipe(&mut terminated);
    (status == CR_SUCCESS).then_some(devnode)
}

pub(crate) fn property(devnode: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut kind = DEVPROPTYPE::default();
    let mut size = 0u32;
    // SAFETY: a size query; it reports the buffer as too small.
    let _ = unsafe { CM_Get_DevNode_PropertyW(devnode, key, &mut kind, None, &mut size, 0) };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: the buffer holds `size` bytes.
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            devnode,
            key,
            &mut kind,
            Some(buffer.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (status == CR_SUCCESS).then_some(buffer)
}

/// A string property's bytes, up to the first NUL.
pub(crate) fn text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// A string property that is there and not blank.
pub(crate) fn string(devnode: u32, key: &DEVPROPKEY) -> Option<String> {
    let value = text(&property(devnode, key)?);
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
