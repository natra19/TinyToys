//! What wakes the sound thread: its own event for commands and lost devices, and the devices'.

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::time::Duration;

use tt_core::capture::audio::Source;
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::handle::OwnedHandle;

/// An auto-reset event, unnamed.
pub(super) fn event() -> windows::core::Result<OwnedHandle> {
    // SAFETY: no attributes and no name.
    unsafe { CreateEventW(None, false, false, None) }.map(OwnedHandle)
}

pub(super) struct Signal {
    event: OwnedHandle,
    /// One bit for each [`Source`].
    lost: AtomicU8,
}

// SAFETY: an event handle may be set and waited on from any thread, and it is closed only when
// the last owner of the value is gone.
unsafe impl Send for Signal {}
// SAFETY: as above; the other field is atomic.
unsafe impl Sync for Signal {}

impl Signal {
    pub(super) fn new() -> windows::core::Result<Self> {
        Ok(Self {
            event: event()?,
            lost: AtomicU8::new(0),
        })
    }

    pub(super) fn wake(&self) {
        // SAFETY: a live event. It can only fail for a bad handle; the thread then wakes by
        // its time limit.
        let _ = unsafe { SetEvent(self.event.0) };
    }

    /// Does not block: safe in a device notification.
    pub(super) fn lose(&self, source: Source) {
        self.lost.fetch_or(1 << source as u8, SeqCst);
        self.wake();
    }

    pub(super) fn take_lost(&self) -> impl Iterator<Item = Source> {
        let bits = self.lost.swap(0, SeqCst);
        [Source::System, Source::Microphone]
            .into_iter()
            .filter(move |&source| bits & (1 << source as u8) != 0)
    }

    /// Until something is signalled, at most `limit`.
    pub(super) fn wait(&self, devices: &[HANDLE], limit: Duration) {
        let mut handles = vec![self.event.0];
        handles.extend_from_slice(devices);
        let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the handles are live: the caller keeps the devices open meanwhile.
        if unsafe { WaitForMultipleObjects(&handles, false, millis) } == WAIT_FAILED {
            // Never spin.
            std::thread::sleep(limit);
        }
    }
}
