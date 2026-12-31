//! Starting COM and Media Foundation on a thread, and the clock of the capture.

use std::marker::PhantomData;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{PCWSTR, w};

/// COM (multithreaded) and Media Foundation on the current thread until dropped. Every Media
/// Foundation object of the thread must be released before.
pub(crate) struct Runtime {
    com: bool,
    _thread: PhantomData<*const ()>,
}

impl Runtime {
    pub(crate) fn start() -> windows::core::Result<Self> {
        // SAFETY: balanced by `CoUninitialize` on this thread when it succeeds.
        // It fails on a single-threaded apartment, which works as well.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // SAFETY: balanced by `MFShutdown`.
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            if com {
                // SAFETY: the initialization above.
                unsafe { CoUninitialize() };
            }
            return Err(error);
        }
        Ok(Self {
            com,
            _thread: PhantomData,
        })
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the start succeeded on this thread; nothing can be done about a failure.
        let _ = unsafe { MFShutdown() };
        if self.com {
            // SAFETY: the initialization of `start`, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Whether this Windows has Media Foundation (the N editions need the Media Feature Pack).
pub fn available() -> bool {
    let loads = |name: PCWSTR| {
        // SAFETY: a constant, terminated name; only the system folder is searched.
        match unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) } {
            Ok(library) => {
                // SAFETY: the handle just returned.
                let _ = unsafe { FreeLibrary(library) };
                true
            }
            Err(_) => false,
        }
    };
    loads(w!("mfplat.dll")) && loads(w!("mfreadwrite.dll"))
}

/// The performance counter as a time since the system started: the clock of captured frames and
/// of sound.
pub fn clock() -> Duration {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut value = 0;
        // SAFETY: a valid out pointer; cannot fail since Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&mut value) };
        value.max(1)
    });
    let mut count = 0;
    // SAFETY: as above.
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    let nanos = i128::from(count) * 1_000_000_000 / i128::from(frequency);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(0))
}

/// Media Foundation counts in units of 100 ns.
pub(crate) fn ticks(time: Duration) -> i64 {
    i64::try_from(time.as_nanos() / 100).unwrap_or(i64::MAX)
}
