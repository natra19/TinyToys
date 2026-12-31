//! What this process holds, for leak tests.

use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};

pub fn own_handle_count() -> u32 {
    let mut count = 0;
    // SAFETY: the pseudo handle and a valid out pointer.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) };
    count
}

/// GDI plus USER objects.
pub fn own_gui_resources() -> u32 {
    // SAFETY: the pseudo handle needs no closing.
    unsafe {
        GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS)
            + GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)
    }
}
