//! A normal window behind the windows under test.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

use super::helper::{OwnWindow, pump_until_quit};

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Takes the foreground when a window under test closes. Otherwise an elevated window of
/// the user may get it, and Windows drops the rest of the chord that closed the window:
/// Alt+F4 then leaves Alt down.
///
/// It has its own thread because a window in front has to answer messages.
pub(super) struct Backstop {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Backstop {
    pub(super) fn open() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let thread = thread::spawn(move || {
            let window = OwnWindow::open().ok().filter(OwnWindow::focus);
            // SAFETY: no preconditions.
            let id = unsafe { GetCurrentThreadId() };
            let opened = window.is_some();
            if sender.send(opened.then_some(id)).is_ok() && opened {
                pump_until_quit();
            }
        });
        let thread_id = receiver
            .recv_timeout(OPEN_TIMEOUT)
            .ok()
            .flatten()
            .ok_or("the window behind the tests did not come to the front")?;
        Ok(Self {
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for Backstop {
    fn drop(&mut self) {
        // SAFETY: posting without pointers.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if posted.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}
