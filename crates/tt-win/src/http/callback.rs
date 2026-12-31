//! The status callback and what WinHTTP may touch from its threads.
//!
//! Lifetime: each request has one [`Context`] in an `Arc`. [`Context::attach`] hands WinHTTP a
//! reference of its own as the handle's context value; it is given back only in
//! `HANDLE_CLOSING`, the last callback of a handle. So the buffers stay valid for as long as
//! WinHTTP can still write into or read from them, also after the owner gave up and closed the
//! handle. The callback reads nothing but `events`, never calls WinHTTP and never unwinds.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use windows::Win32::Networking::WinHttp as wh;

use super::error::HttpError;
use super::handle::Handle;

/// Bytes read or written at a time.
pub(super) const CHUNK: usize = 64 * 1024;

#[derive(Debug)]
pub(super) enum Event {
    Resolving,
    Connecting,
    Connected,
    Sending,
    Sent,
    SendDone,
    Written(usize),
    Headers,
    Available(usize),
    Read(usize),
    SecureFailure(u32),
    Failed(u32),
    Cancel,
}

pub(super) struct Context {
    events: Sender<Event>,
    /// Owned by WinHTTP from `WinHttpReadData` until `Read`; otherwise by the calling thread.
    read: UnsafeCell<Box<[u8]>>,
    /// Owned by WinHTTP from `WinHttpWriteData` until `Written`; otherwise by the calling
    /// thread.
    write: UnsafeCell<Box<[u8]>>,
    #[cfg(test)]
    _alive: Arc<()>,
}

// SAFETY: the callback threads read `events` only, which is `Sync`. The buffers are reached
// through the unsafe accessors, by the one thread that owns the request; WinHTTP's own use of
// them ends before that thread looks again.
unsafe impl Sync for Context {}

impl Context {
    pub(super) fn new(events: Sender<Event>, #[cfg(test)] alive: Arc<()>) -> Arc<Self> {
        Arc::new(Self {
            events,
            read: UnsafeCell::new(vec![0; CHUNK].into_boxed_slice()),
            write: UnsafeCell::new(vec![0; CHUNK].into_boxed_slice()),
            #[cfg(test)]
            _alive: alive,
        })
    }

    /// Makes this the context value of a request handle and gives WinHTTP its reference.
    pub(super) fn attach(self: &Arc<Self>, request: &Handle) -> Result<(), HttpError> {
        let raw = Arc::into_raw(Arc::clone(self)).expose_provenance();
        let set = request.set(wh::WINHTTP_OPTION_CONTEXT_VALUE, &raw.to_ne_bytes());
        if set.is_err() {
            // SAFETY: WinHTTP did not store the value, so the reference is still ours.
            drop(unsafe { Arc::from_raw(std::ptr::with_exposed_provenance::<Self>(raw)) });
        }
        set
    }

    /// # Safety
    ///
    /// No read may be pending, and the slice must be dropped before the next one starts.
    pub(super) unsafe fn read_data(&self, len: usize) -> &[u8] {
        // SAFETY: the caller keeps WinHTTP away from the buffer while the slice lives.
        let buffer: &[u8] = unsafe { &*self.read.get() };
        &buffer[..len.min(buffer.len())]
    }

    /// The pointer for `WinHttpReadData`, valid for [`CHUNK`] bytes.
    pub(super) fn read_buffer(&self) -> *mut u8 {
        // SAFETY: only the address is taken; no read is pending when this is called.
        unsafe { (*self.read.get()).as_mut_ptr() }
    }

    /// # Safety
    ///
    /// No write may be pending, and the slice must be dropped before the next one starts.
    #[allow(clippy::mut_from_ref)]
    pub(super) unsafe fn write_buffer(&self) -> &mut [u8] {
        // SAFETY: the caller keeps WinHTTP and other borrows away while the slice lives.
        unsafe { &mut *self.write.get() }
    }
}

pub(super) unsafe extern "system" fn status_callback(
    _handle: *mut c_void,
    context: usize,
    status: u32,
    info: *mut c_void,
    info_len: u32,
) {
    // Session and connect handles carry no context.
    if context == 0 {
        return;
    }
    let context = std::ptr::with_exposed_provenance::<Context>(context);
    // A panic must not cross into WinHTTP; there is nothing to report it to.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if status == wh::WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
            // SAFETY: the last callback of this handle gives WinHTTP's reference back.
            drop(unsafe { Arc::from_raw(context) });
            return;
        }
        // SAFETY: WinHTTP's reference keeps the context alive until HANDLE_CLOSING.
        let context = unsafe { &*context };
        // SAFETY: `info` and `info_len` are those WinHTTP passed for this status.
        if let Some(event) = unsafe { event(status, info, info_len) } {
            // The owner is gone after cancel.
            let _ = context.events.send(event);
        }
    }));
}

/// # Safety
///
/// `info` must be what WinHTTP passes with `status`.
unsafe fn event(status: u32, info: *mut c_void, info_len: u32) -> Option<Event> {
    Some(match status {
        wh::WINHTTP_CALLBACK_STATUS_RESOLVING_NAME => Event::Resolving,
        wh::WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER => Event::Connecting,
        wh::WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER => Event::Connected,
        wh::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST => Event::Sending,
        wh::WINHTTP_CALLBACK_STATUS_REQUEST_SENT => Event::Sent,
        wh::WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Event::SendDone,
        wh::WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Event::Headers,
        wh::WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE if !info.is_null() => {
            // SAFETY: for this status `info` points to the number of bytes available.
            Event::Available(unsafe { info.cast::<u32>().read_unaligned() } as usize)
        }
        wh::WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Event::Read(info_len as usize),
        wh::WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE if !info.is_null() => {
            // SAFETY: for this status `info` points to the number of bytes written.
            Event::Written(unsafe { info.cast::<u32>().read_unaligned() } as usize)
        }
        wh::WINHTTP_CALLBACK_STATUS_SECURE_FAILURE if !info.is_null() => {
            // SAFETY: for this status `info` points to a DWORD of flags.
            Event::SecureFailure(unsafe { info.cast::<u32>().read_unaligned() })
        }
        wh::WINHTTP_CALLBACK_STATUS_REQUEST_ERROR if !info.is_null() => {
            // SAFETY: for this status `info` points to a WINHTTP_ASYNC_RESULT.
            let result = unsafe { info.cast::<wh::WINHTTP_ASYNC_RESULT>().read_unaligned() };
            Event::Failed(result.dwError)
        }
        _ => return None,
    })
}
