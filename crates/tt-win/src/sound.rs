//! The system notification sound.

use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;

/// Plays the default system sound. Returns at once.
pub fn notify() {
    // SAFETY: no preconditions. A missing sound device is not an error worth showing.
    let _ = unsafe { MessageBeep(MB_OK) };
}
