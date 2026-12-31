//! Whether this thread is showing a menu.

use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO, GetGUIThreadInfo,
};

/// True inside the modal loop of a menu opened by the calling thread.
pub fn is_open() -> bool {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and says its size; the thread is the calling one.
    let read = unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) };
    read.is_ok() && (info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0)) != 0
}

mod pictures;

pub use pictures::decorate;
