//! What identifies and names the program behind a window. Cached for one reading.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_SUCCESS, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_FileDescription};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::{PCWSTR, PWSTR};

use tt_core::switcher::RawWindow;

use super::Detail;
use crate::focus::Target;
use crate::handle::{OwnedHandle, hwnd, wide};

/// The longest AppUserModelID is 128 characters.
const APP_ID_UNITS: usize = 256;

#[derive(Clone, Default)]
struct Process {
    app_id: Option<String>,
    exe: Option<PathBuf>,
    description: Option<String>,
}

pub(super) struct Cache {
    detail: Detail,
    processes: HashMap<u32, Process>,
    elevated: HashMap<u32, bool>,
    names: HashMap<String, Option<String>>,
}

impl Cache {
    pub(super) fn new(detail: Detail) -> Self {
        Self {
            detail,
            processes: HashMap::new(),
            elevated: HashMap::new(),
            names: HashMap::new(),
        }
    }

    /// `app_pid` is the process of the app: of the hosted one for a Store app.
    pub(super) fn fill(&mut self, raw: &mut RawWindow, app_pid: u32) {
        let detail = self.detail;
        let process = self
            .processes
            .entry(app_pid)
            .or_insert_with(|| process(app_pid, detail));
        raw.process_app_id.clone_from(&process.app_id);
        raw.exe.clone_from(&process.exe);
        raw.description.clone_from(&process.description);
        // Left out for a hung window, to be sure nothing waits for it.
        if !raw.hung {
            raw.window_app_id = window_app_id(raw.window);
        }
        if detail == Detail::Identity {
            return;
        }
        raw.elevated = *self
            .elevated
            .entry(raw.pid)
            .or_insert_with(|| Target::from_window(raw.window).is_some_and(|t| t.is_above_us()));
        if let Some(id) = raw.window_app_id.as_ref().or(raw.process_app_id.as_ref()) {
            raw.display_name = self
                .names
                .entry(id.clone())
                .or_insert_with(|| apps_folder_name(id))
                .clone();
        }
    }
}

fn process(pid: u32, detail: Detail) -> Process {
    // SAFETY: no preconditions; the handle is owned by the result.
    let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
    let Ok(handle) = opened.map(OwnedHandle) else {
        return Process::default();
    };
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is passed with its length, which receives the used part.
    let path = unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let exe = path
        .ok()
        .and_then(|()| buffer.get(..length as usize))
        .map(|units| PathBuf::from(String::from_utf16_lossy(units)));
    let mut id = [0u16; APP_ID_UNITS];
    let mut length = id.len() as u32;
    // SAFETY: the buffer is passed with its length.
    let found =
        unsafe { GetApplicationUserModelId(handle.0, &mut length, Some(PWSTR(id.as_mut_ptr()))) };
    // `length` counts the terminating NUL.
    let app_id = (found == ERROR_SUCCESS)
        .then(|| id.get(..(length as usize).saturating_sub(1)))
        .flatten()
        .map(String::from_utf16_lossy);
    let description = exe
        .as_deref()
        .filter(|_| detail == Detail::Full)
        .and_then(description);
    Process {
        app_id,
        exe,
        description,
    }
}

fn window_app_id(window: isize) -> Option<String> {
    // SAFETY: a stale handle makes the call fail.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd(window)) }.ok()?;
    // SAFETY: the key is a constant; the value frees itself on drop.
    let value = unsafe { store.GetValue(&PKEY_AppUserModel_ID) }.ok()?;
    Some(value.to_string()).filter(|id| !id.is_empty())
}

/// Takes ownership of a string the shell allocated.
fn take(text: PWSTR) -> Option<String> {
    // SAFETY: a non-null, NUL-terminated string from the shell, freed once here.
    let owned = unsafe {
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        owned
    };
    owned.filter(|s| !s.trim().is_empty())
}

pub(super) fn shell_item(name: &str) -> Option<IShellItem2> {
    let name = wide(name);
    // SAFETY: the name is NUL-terminated and outlives the call.
    unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }.ok()
}

/// The parsing name of an AppUserModelID in the AppsFolder.
pub(super) fn apps_folder(app_id: &str) -> String {
    format!(r"shell:AppsFolder\{app_id}")
}

fn apps_folder_name(app_id: &str) -> Option<String> {
    let item = shell_item(&apps_folder(app_id))?;
    // SAFETY: plain COM call; the string is owned by `take`.
    take(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?)
}

fn description(exe: &Path) -> Option<String> {
    let path = exe.to_str()?;
    // Network files are never read: the server may not answer.
    if path.starts_with(r"\\") {
        return None;
    }
    let key: PROPERTYKEY = PKEY_FileDescription;
    let item = shell_item(path)?;
    // SAFETY: the key is valid; the string is owned by `take`.
    take(unsafe { item.GetString(&key) }.ok()?)
}
