//! The open clipboard as a value.

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    OpenClipboard, SetClipboardData,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

use super::{ClipboardError, global};

const OPEN_TRIES: u32 = 10;
const OPEN_WAIT: Duration = Duration::from_millis(50);

/// Open for this thread until dropped. A private message-only window is the
/// owner, because `SetClipboardData` fails without one.
pub(crate) struct OpenedClipboard {
    /// The private owner window; `None` when the caller supplied the owner.
    window: Option<HWND>,
    open: bool,
}

impl OpenedClipboard {
    pub(crate) fn open() -> Result<Self, ClipboardError> {
        // SAFETY: a message-only STATIC window, destroyed on this thread.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }?;
        for attempt in 0..OPEN_TRIES {
            // SAFETY: `window` belongs to this thread.
            if unsafe { OpenClipboard(Some(window)) }.is_ok() {
                return Ok(Self {
                    window: Some(window),
                    open: true,
                });
            }
            if attempt + 1 < OPEN_TRIES {
                thread::sleep(OPEN_WAIT);
            }
        }
        // SAFETY: created above on this thread; nothing to do if it fails.
        let _ = unsafe { DestroyWindow(window) };
        Err(ClipboardError::Busy)
    }

    /// Opens with `owner` as the window that renders delayed data.
    #[cfg(feature = "test-support")]
    pub(crate) fn open_as(owner: HWND) -> Result<Self, ClipboardError> {
        // SAFETY: the caller's window lives longer than the returned value.
        unsafe { OpenClipboard(Some(owner)) }.map_err(|_| ClipboardError::Busy)?;
        Ok(Self {
            window: None,
            open: true,
        })
    }

    /// Format ids in the order the clipboard enumerates them.
    pub(crate) fn formats(&self) -> Vec<u32> {
        let mut formats = Vec::new();
        let mut id = 0;
        loop {
            // SAFETY: the clipboard is open.
            id = unsafe { EnumClipboardFormats(id) };
            if id == 0 {
                return formats;
            }
            formats.push(id);
        }
    }

    /// Size in bytes of a format held in global memory, after rendering it.
    pub(crate) fn size(&self, format: u32) -> usize {
        // SAFETY: the clipboard is open and keeps ownership of the handle.
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else {
            return 0;
        };
        global::size(HGLOBAL(handle.0))
    }

    /// Bytes of a format held in global memory. May wait for the owner to render
    /// it. Must not be asked for handle formats such as `CF_BITMAP`.
    pub(crate) fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open and keeps ownership of the handle.
        let handle = unsafe { GetClipboardData(format) }.ok()?;
        global::read(HGLOBAL(handle.0), super::SIZE_LIMIT)
    }

    pub(crate) fn empty(&self) -> Result<(), ClipboardError> {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }?;
        Ok(())
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn set(&self, format: u32, data: &[u8]) -> Result<(), ClipboardError> {
        self.set_block(format, global::Block::new(data)?)
    }

    pub(crate) fn set_block(
        &self,
        format: u32,
        block: global::Block,
    ) -> Result<(), ClipboardError> {
        // SAFETY: the clipboard is open; on success the system owns the block.
        unsafe { SetClipboardData(format, Some(HANDLE(block.0.0))) }?;
        std::mem::forget(block);
        Ok(())
    }

    /// Closes after writing and returns the sequence number, or `None` if another
    /// program has taken the clipboard over in the meantime.
    pub(crate) fn close(mut self) -> Option<u32> {
        // SAFETY: open on this thread; `Drop` is told not to close it again.
        let _ = unsafe { CloseClipboard() };
        self.open = false;
        let sequence = super::sequence_number();
        // Read the owner after the number: a later writer would have replaced it.
        // SAFETY: no preconditions.
        let owner = unsafe { GetClipboardOwner() }.ok();
        (owner == self.window).then_some(sequence)
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        // SAFETY: opened and created by this value on this thread.
        unsafe {
            if self.open {
                let _ = CloseClipboard();
            }
            if let Some(window) = self.window {
                let _ = DestroyWindow(window);
            }
        }
    }
}
