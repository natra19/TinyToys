//! Facts of the desktop the popup needs. The work area and scale under a point are
//! [`crate::window_style::monitor_at`], the cursor [`crate::window_style::cursor_position`].

use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

#[cfg(test)]
mod tests;

/// The Windows "Animation effects" setting; on when it cannot be read.
pub fn animations_enabled() -> bool {
    let mut enabled = BOOL::from(true);
    // SAFETY: this action writes one BOOL to the pointer.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}
