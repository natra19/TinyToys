//! Global hotkeys on the system window.

use std::rc::Rc;

use windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MAPVK_VSC_TO_VK, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    MapVirtualKeyW, RegisterHotKey, UnregisterHotKey,
};

use crate::input::Modifiers;
use crate::system_window::{SystemWindow, WindowHandle};

#[derive(Debug, thiserror::Error)]
pub enum HotkeyError {
    /// Windows or another program already owns this combination.
    #[error("the hotkey is already taken")]
    Taken,
    #[error("could not register the hotkey: {0}")]
    Os(windows::core::Error),
}

/// A registered hotkey, released on drop.
pub struct Hotkey {
    window: Rc<WindowHandle>,
    id: i32,
}

impl Hotkey {
    pub fn id(&self) -> i32 {
        self.id
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        // SAFETY: registered for this window on this thread (the type is not Send).
        if let Err(error) = unsafe { UnregisterHotKey(Some(self.window.hwnd), self.id) } {
            tracing::warn!(
                id = self.id,
                code = error.code().0,
                "could not unregister a hotkey"
            );
        }
    }
}

/// Scan code of the key left of 1.
const BACKQUOTE_SCAN: u32 = 0x29;

/// The virtual key of the key left of 1 in the current keyboard layout; `None` when the layout
/// gives it none.
pub fn backquote_key() -> Option<u16> {
    // SAFETY: translates a number; no pointers or handles are involved.
    let key = unsafe { MapVirtualKeyW(BACKQUOTE_SCAN, MAPVK_VSC_TO_VK) };
    u16::try_from(key).ok().filter(|key| *key != 0)
}

fn flags(mods: Modifiers, repeats: bool) -> HOT_KEY_MODIFIERS {
    [
        (mods.ctrl, MOD_CONTROL),
        (mods.alt, MOD_ALT),
        (mods.shift, MOD_SHIFT),
        (mods.win, MOD_WIN),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(
        if repeats {
            HOT_KEY_MODIFIERS(0)
        } else {
            MOD_NOREPEAT
        },
        |all, (_, flag)| all | flag,
    )
}

impl SystemWindow {
    /// Registers `mods + vk`; presses arrive as `SystemEvent::Hotkey(id)`.
    /// `id` must be unique among the live hotkeys of this window (0..=0xBFFF).
    /// A held key is reported once.
    pub fn register_hotkey(
        &self,
        id: i32,
        mods: Modifiers,
        vk: u16,
    ) -> Result<Hotkey, HotkeyError> {
        self.register(id, flags(mods, false), vk)
    }

    /// [`Self::register_hotkey`], but a held key is reported again and again, as the hold mode
    /// of the window switcher needs.
    pub fn register_repeating_hotkey(
        &self,
        id: i32,
        mods: Modifiers,
        vk: u16,
    ) -> Result<Hotkey, HotkeyError> {
        self.register(id, flags(mods, true), vk)
    }

    fn register(&self, id: i32, flags: HOT_KEY_MODIFIERS, vk: u16) -> Result<Hotkey, HotkeyError> {
        // SAFETY: the window is alive and belongs to this thread.
        unsafe { RegisterHotKey(Some(self.handle.hwnd), id, flags, u32::from(vk)) }.map_err(
            |error| {
                if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
                    HotkeyError::Taken
                } else {
                    HotkeyError::Os(error)
                }
            },
        )?;
        Ok(Hotkey {
            window: self.handle.clone(),
            id,
        })
    }
}

#[cfg(test)]
mod tests;
