//! An out-of-context WinEvent hook that is removed on drop.

use windows::Win32::UI::Accessibility::{
    HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENTPROC,
};
use windows::Win32::UI::WindowsAndMessaging::WINEVENT_OUTOFCONTEXT;

#[cfg(feature = "test-support")]
pub(crate) static LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) struct Hook(HWINEVENTHOOK);

impl Hook {
    /// Listens to `min..=max`; 0 means every process or thread. `flags` are added to
    /// `WINEVENT_OUTOFCONTEXT`, so nothing is loaded into another process.
    pub(crate) fn new(
        (min, max): (u32, u32),
        (pid, thread): (u32, u32),
        flags: u32,
        callback: WINEVENTPROC,
    ) -> Option<Self> {
        let flags = WINEVENT_OUTOFCONTEXT | flags;
        // SAFETY: an out-of-context hook with a plain function, removed by `drop`.
        let handle = unsafe { SetWinEventHook(min, max, None, callback, pid, thread, flags) };
        if handle.is_invalid() {
            return None;
        }
        #[cfg(feature = "test-support")]
        LIVE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(Self(handle))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: installed by this thread (the type is not Send).
        if !unsafe { UnhookWinEvent(self.0) }.as_bool() {
            tracing::warn!("could not remove a window event hook");
        }
        #[cfg(feature = "test-support")]
        LIVE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
