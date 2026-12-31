//! Handing an address, a file or a system tool to the Windows shell.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use crate::handle::wide;

/// Values above this mean `ShellExecuteW` succeeded.
const SHELL_SUCCESS: isize = 32;

#[derive(Debug, thiserror::Error)]
#[error("nothing opened the address (code {0})")]
pub struct OpenError(isize);

/// Opens `url` the way a click in a browser's address list would. No command line is built.
/// The caller must have checked the scheme: a path would be run.
pub fn open_url(url: &str) -> Result<(), OpenError> {
    execute(url, None)
}

fn execute(file: &str, parameters: Option<&str>) -> Result<(), OpenError> {
    let file = wide(file);
    let parameters = parameters.map(wide);
    let parameters = parameters
        .as_ref()
        .map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr()));
    // SAFETY: the strings are NUL-terminated and outlive the call; COM is released only if
    // this call initialised it.
    let code = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let instance = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            parameters,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if com.is_ok() {
            CoUninitialize();
        }
        instance.0 as isize
    };
    if code > SHELL_SUCCESS {
        Ok(())
    } else {
        Err(OpenError(code))
    }
}

/// The full path of a file in System32, so that nothing else of that name is run.
fn system_file(name: &str) -> Result<String, OpenError> {
    let mut directory = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetSystemDirectoryW(Some(&mut directory)) } as usize;
    if length == 0 || length >= directory.len() {
        return Err(OpenError(0));
    }
    let directory = String::from_utf16_lossy(&directory[..length]);
    Ok(format!(r"{directory}\{name}"))
}

/// Opens Windows Task Manager from System32. Windows handles its elevation.
pub fn open_task_manager() -> Result<(), OpenError> {
    open_url(&system_file("taskmgr.exe")?)
}

/// Opens Device Manager: the `devmgmt.msc` of System32 in the `mmc.exe` of System32. Windows
/// handles its elevation.
pub fn open_device_manager() -> Result<(), OpenError> {
    let console = format!("\"{}\"", system_file("devmgmt.msc")?);
    execute(&system_file("mmc.exe")?, Some(&console))
}

/// Opens Windows Settings on the Language & region page (`ms-settings:regionlanguage`).
pub fn open_language_settings() -> Result<(), OpenError> {
    open_url("ms-settings:regionlanguage")
}

#[derive(Debug, thiserror::Error)]
#[error("could not show the file: {0}")]
pub struct RevealError(#[from] crate::OsError);

/// Opens Explorer on the folder of `path` with the file selected. No command line is built.
pub fn reveal_in_explorer(path: &Path) -> Result<(), RevealError> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the path is NUL-terminated; the item list is freed once; COM is released only
    // if this call initialised it.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let mut item = std::ptr::null_mut();
        let shown = SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut item, 0, None)
            // With no children given, the item itself is selected in its folder.
            .and_then(|()| SHOpenFolderAndSelectItems(item, None, 0));
        CoTaskMemFree(Some(item.cast_const().cast()));
        if com.is_ok() {
            CoUninitialize();
        }
        Ok(shown?)
    }
}
