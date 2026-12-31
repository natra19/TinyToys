//! The response: its head, then the body one chunk at a time.

use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp as wh;

use super::callback::{CHUNK, Event};
use super::error::HttpError;
use super::exchange::Exchange;
use super::handle::failure;
use super::info::{Timing, Tls};

/// What a waiting request is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Resolving,
    Connecting,
    Securing,
    Sending,
    Waiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpVersion {
    Http10,
    Http11,
    Http2,
}

/// Everything known once the headers are there.
pub struct Head {
    pub status: u16,
    /// The status text, as sent; empty over HTTP/2.
    pub reason: Vec<u8>,
    pub version: HttpVersion,
    /// Names and values as the server's bytes, duplicates kept. Those of one name are in the
    /// order sent; Windows reorders across names.
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    /// The request went over a connection that was already open.
    pub reused: bool,
    pub timing: Timing,
    /// The address connected to: the proxy's, when there is one.
    pub server: Option<SocketAddr>,
    /// `None` for http.
    pub tls: Option<Tls>,
}

impl Head {
    /// The first value of a header, whatever the case of its name.
    pub fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name.as_bytes()))
            .map(|(_, value)| value.as_slice())
    }
}

impl fmt::Debug for Head {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Head({}, {} headers)", self.status, self.headers.len())
    }
}

/// A response being received. Dropping it closes the request.
///
/// Nothing is read ahead: a chunk is asked from Windows only when [`Response::chunk`] is
/// called, so a slow reader slows the server down instead of filling memory.
///
/// A body that ends before `Content-Length` is **not** an error to WinHTTP: compare
/// [`Response::received`] with the header once `chunk` returns `None`.
pub struct Response {
    head: Head,
    body: Body,
    silence: Option<Duration>,
    received: u64,
}

enum Body {
    Open(Box<Exchange>),
    Done,
    Failed(HttpError),
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.head, f)
    }
}

impl Response {
    pub(super) fn new(head: Head, exchange: Exchange, silence: Duration) -> Self {
        Self {
            head,
            body: Body::Open(Box::new(exchange)),
            silence: Some(silence),
            received: 0,
        }
    }

    pub fn head(&self) -> &Head {
        &self.head
    }

    /// Body bytes received so far, as sent: still encoded.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// The longest wait for the next chunk; `None` for no limit, as for an event stream.
    /// It starts as the request's timeout.
    pub fn set_silence_limit(&mut self, limit: Option<Duration>) {
        self.silence = limit;
    }

    /// The next part of the body, at most 64 KiB; `None` at its end. After an error every
    /// further call returns it again.
    pub fn chunk(&mut self) -> Result<Option<&[u8]>, HttpError> {
        let read = match &mut self.body {
            Body::Done => return Ok(None),
            Body::Failed(error) => return Err(error.clone()),
            Body::Open(exchange) => read(exchange, self.silence),
        };
        match read {
            Ok(0) => {
                self.body = Body::Done;
                Ok(None)
            }
            Ok(len) => {
                self.received += len as u64;
                let Body::Open(exchange) = &self.body else {
                    return Ok(None);
                };
                // SAFETY: the read has completed, and the next one needs `&mut self`, which
                // ends this borrow first.
                Ok(Some(unsafe { exchange.context.read_data(len) }))
            }
            Err(error) => {
                // Closes the request: nothing may be started on it again.
                self.body = Body::Failed(error.clone());
                Err(error)
            }
        }
    }
}

/// Asks how much has arrived, then reads that much. A read alone would wait until its buffer
/// is full, and an event stream would show nothing for a long time.
fn read(exchange: &mut Exchange, silence: Option<Duration>) -> Result<usize, HttpError> {
    exchange.check_cancel()?;
    let deadline = silence.and_then(|limit| Instant::now().checked_add(limit));
    // SAFETY: an open request; no other query or read is pending, as each one is waited for.
    unsafe { wh::WinHttpQueryDataAvailable(exchange.request.raw(), std::ptr::null_mut()) }
        .map_err(|e| failure(&e))?;
    let available = exchange.wait_for(deadline, |event| match event {
        Event::Available(len) => Some(*len),
        _ => None,
    })?;
    if available == 0 {
        return Ok(0);
    }
    // SAFETY: the buffer belongs to the context, which outlives the request handle, and no
    // other read is pending.
    unsafe {
        wh::WinHttpReadData(
            exchange.request.raw(),
            exchange.context.read_buffer().cast(),
            available.min(CHUNK) as u32,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| failure(&e))?;
    exchange.wait_for(deadline, |event| match event {
        Event::Read(len) => Some(*len),
        _ => None,
    })
}
