//! Which adapters drive a display.

use std::collections::HashSet;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LUID};

fn value(luid: LUID) -> u64 {
    u64::from(luid.HighPart as u32) << 32 | u64::from(luid.LowPart)
}

/// The LUIDs on either end of the active display paths; empty if Windows gives none.
pub(super) fn driving() -> HashSet<u64> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: valid out pointers.
    let status =
        unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
    if status != ERROR_SUCCESS {
        return HashSet::new();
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
        return HashSet::new();
    }
    path_list
        .iter()
        .take(paths as usize)
        .flat_map(|p| [value(p.sourceInfo.adapterId), value(p.targetInfo.adapterId)])
        .collect()
}
