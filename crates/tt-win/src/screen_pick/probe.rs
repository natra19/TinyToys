//! What the desktop tests need to look at, and failures they can inject.

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetCurrentProcessId, GetGuiResources,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_HWNDPREV, GetClassNameW, GetWindow, GetWindowThreadProcessId,
};
use windows::core::BOOL;

use super::overlay::CLASS_NAME;
use crate::handle::{OwnedHandle, hwnd};

mod canvas;
mod send;

pub use canvas::{Canvas, Patch};
pub use send::{Held, mouse_button, post, post_mouse, wheel};

/// A failure the next picking runs into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Capture = 1,
    /// Creating a window, with the overlays already up.
    Window,
    Focus,
    /// A panic on the picking thread once the overlays are up.
    Panic,
}

static FAULT: AtomicU8 = AtomicU8::new(0);

pub fn inject(fault: Fault) {
    FAULT.store(fault as u8, SeqCst);
}

/// True once, for the injected fault.
pub(super) fn hit(fault: Fault) -> bool {
    FAULT
        .compare_exchange(fault as u8, 0, SeqCst, SeqCst)
        .is_ok()
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    let mut class = [0u16; 64];
    let mut pid = 0;
    // SAFETY: valid buffers; `list` is the vector `overlays` passes in.
    unsafe {
        let length = GetClassNameW(window, &mut class);
        GetWindowThreadProcessId(window, Some(&mut pid));
        let class = String::from_utf16_lossy(&class[..length.max(0) as usize]);
        if pid == GetCurrentProcessId() && CLASS_NAME.to_string().is_ok_and(|n| n == class) {
            (*(list.0 as *mut Vec<isize>)).push(window.0 as isize);
        }
    }
    true.into()
}

/// The overlay windows of this process.
pub fn overlays() -> Vec<isize> {
    let mut found: Vec<isize> = Vec::new();
    let list = LPARAM(&raw mut found as isize);
    // SAFETY: the callback only runs during this call.
    let _ = unsafe { EnumWindows(Some(collect), list) };
    found
}

/// Whether `upper` is higher in the stacking order than `lower`.
pub fn is_above(upper: isize, lower: isize) -> bool {
    let mut window = hwnd(lower);
    // The bound keeps a changing window list from looping.
    for _ in 0..1000 {
        // SAFETY: any handle value may be queried.
        let Ok(previous) = (unsafe { GetWindow(window, GW_HWNDPREV) }) else {
            return false;
        };
        if previous.0 as isize == upper {
            return true;
        }
        window = previous;
    }
    false
}

/// GDI and USER objects of this process.
pub fn gui_objects() -> (u32, u32) {
    // SAFETY: the pseudo handle of this process.
    unsafe {
        let process = GetCurrentProcess();
        (
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        )
    }
}

/// Threads of this process.
pub fn threads() -> usize {
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut count = 0;
    // SAFETY: the snapshot is closed by its owner; `entry` has its size set.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
            return 0;
        };
        let snapshot = OwnedHandle(snapshot);
        let mut more = Thread32First(snapshot.0, &mut entry).is_ok();
        while more {
            count += usize::from(entry.th32OwnerProcessID == GetCurrentProcessId());
            more = Thread32Next(snapshot.0, &mut entry).is_ok();
        }
    }
    count
}

/// Private bytes and working set of this process.
pub fn memory() -> (usize, usize) {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: `counters` is passed with its size.
    let read =
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) };
    if read.is_err() {
        return (0, 0);
    }
    (counters.PrivateUsage, counters.WorkingSetSize)
}
