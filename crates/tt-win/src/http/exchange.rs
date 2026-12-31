//! One request on its way: the handles, and the waiting for what the callback posts.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp as wh;
use windows::core::HSTRING;

use super::body::{Source, body_lengths};
use super::callback::{CHUNK, Context, Event};
use super::cancel::Cancel;
use super::error::{HttpError, HttpErrorKind};
use super::handle::{Handle, failure};
use super::headers::{self, response_text};
use super::info::{self, Timing, Tls};
use super::options::{configure, open_request};
use super::request::{BodyPart, Request};
use super::response::{Head, HttpVersion, Phase, Response};
use super::session::{Session, SessionHandle};

impl Session {
    /// Sends `request` and returns when the response headers are there. Blocks the calling
    /// thread; `on_phase` runs on it.
    ///
    /// The request is only borrowed, so it can be sent again, also at the same time; files are
    /// read from the start.
    pub fn send(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_phase: &mut dyn FnMut(Phase),
    ) -> Result<Response, HttpError> {
        let started = Instant::now();
        request.check()?;
        let lengths = body_lengths(&request.body)?;
        let session = self.pick(
            &request.proxy,
            request.certificates,
            request.client_certificate.is_some(),
        )?;
        let mut exchange = Exchange::open(session, request, cancel)?;
        exchange.limit = request.timeout;
        exchange.deadline = started.checked_add(request.timeout);
        let mut progress = Progress {
            secure: request.https,
            reused: true,
            has_body: lengths.iter().any(|&length| length > 0),
            sent_at: None,
            phase: None,
            on_phase,
        };
        match exchange.transmit(&request.body, &lengths, &mut progress) {
            Ok(()) => {
                progress.enter(Phase::Waiting);
                exchange.receive(&mut progress)?;
            }
            // A server may answer (413, 401) and close while the body is still going out.
            // Its answer says more than the broken connection, so it is asked for; Windows
            // often has dropped it with the connection. Nothing is sent again.
            Err(error) if error.kind == HttpErrorKind::ConnectionLost => {
                exchange.receive(&mut progress).map_err(|late| {
                    if late.kind == HttpErrorKind::Cancelled {
                        late
                    } else {
                        error
                    }
                })?;
            }
            Err(error) => return Err(error),
        }
        let timing = Timing {
            waiting: progress
                .sent_at
                .map_or(Duration::ZERO, |sent| sent.elapsed()),
            until_headers: started.elapsed(),
            ..Timing::default()
        };
        let head = exchange.head(progress.reused, request.https, timing)?;
        Ok(Response::new(head, exchange, request.timeout))
    }
}

struct Progress<'a> {
    secure: bool,
    /// No connection was opened.
    reused: bool,
    has_body: bool,
    /// When the request had gone out in full.
    sent_at: Option<Instant>,
    phase: Option<Phase>,
    on_phase: &'a mut dyn FnMut(Phase),
}

impl Progress<'_> {
    fn enter(&mut self, phase: Phase) {
        if self.phase != Some(phase) {
            self.phase = Some(phase);
            if phase == Phase::Waiting {
                self.sent_at = Some(Instant::now());
            }
            (self.on_phase)(phase);
        }
    }

    fn note(&mut self, event: &Event) {
        match event {
            Event::Resolving => self.enter(Phase::Resolving),
            Event::Connecting => {
                self.reused = false;
                self.enter(Phase::Connecting);
            }
            Event::Connected if self.secure => self.enter(Phase::Securing),
            Event::Sending => self.enter(Phase::Sending),
            // Without a body WinHTTP reports the send complete only when the server answers,
            // so this is the only sign that the waiting has begun.
            Event::Sent if !self.has_body => self.enter(Phase::Waiting),
            _ => {}
        }
    }
}

/// Field order is drop order: the request is closed before its connection and session.
pub(super) struct Exchange {
    pub(super) request: Handle,
    _connect: Handle,
    _session: Arc<SessionHandle>,
    pub(super) context: Arc<Context>,
    events: Receiver<Event>,
    cancel: Cancel,
    /// Flags of a secure-failure callback, which comes before the error itself.
    secure_flags: u32,
    /// The request's timeout.
    limit: Duration,
    /// Until the headers. It starts over with every part of a body that gets through, and
    /// once more after the last one.
    deadline: Option<Instant>,
}

impl Exchange {
    fn open(
        session: Arc<SessionHandle>,
        request: &Request,
        cancel: &Cancel,
    ) -> Result<Self, HttpError> {
        let (sender, events) = channel();
        if !cancel.listen(sender.clone()) {
            return Err(HttpErrorKind::Cancelled.into());
        }
        // SAFETY: an open session and a NUL-terminated host.
        let connect = Handle::new(unsafe {
            wh::WinHttpConnect(
                session.handle().raw(),
                &HSTRING::from(request.host.as_str()),
                request.port,
                0,
            )
        })?;
        let handle = open_request(&connect, request)?;
        configure(&handle, request)?;
        headers::add(&handle, &request.headers, headers::narrow_add())?;
        let context = Context::new(
            sender,
            #[cfg(test)]
            Arc::clone(&cancel.contexts),
        );
        context.attach(&handle)?;
        Ok(Self {
            request: handle,
            _connect: connect,
            _session: session,
            context,
            events,
            cancel: cancel.clone(),
            secure_flags: 0,
            limit: Duration::ZERO,
            deadline: None,
        })
    }

    /// Waits for the response headers.
    fn receive(&mut self, progress: &mut Progress) -> Result<(), HttpError> {
        // SAFETY: an open request with no operation pending.
        unsafe { wh::WinHttpReceiveResponse(self.request.raw(), std::ptr::null_mut()) }
            .map_err(|e| failure(&e))?;
        self.wait(progress, |event| {
            matches!(event, Event::Headers).then_some(())
        })
    }

    pub(super) fn check_cancel(&self) -> Result<(), HttpError> {
        if self.cancel.is_cancelled() {
            return Err(HttpErrorKind::Cancelled.into());
        }
        Ok(())
    }

    fn transmit(
        &mut self,
        body: &[BodyPart],
        lengths: &[u64],
        progress: &mut Progress,
    ) -> Result<(), HttpError> {
        self.check_cancel()?;
        // At most `MAX_BODY`, so it fits.
        let total = lengths.iter().sum::<u64>() as u32;
        let context = Arc::as_ptr(&self.context).expose_provenance();
        // SAFETY: an open request, no inline data, and the context value it already has.
        unsafe { wh::WinHttpSendRequest(self.request.raw(), None, None, 0, total, context) }
            .map_err(|e| failure(&e))?;
        self.wait(progress, |event| {
            matches!(event, Event::SendDone).then_some(())
        })?;
        for (part, &length) in body.iter().zip(lengths) {
            let source = match part {
                BodyPart::Bytes(bytes) => Source::Bytes(bytes),
                BodyPart::File(file) => Source::File(file),
            };
            self.write(source, length, progress)?;
        }
        Ok(())
    }

    /// Writes exactly `length` bytes of `source`, one buffer at a time.
    fn write(
        &mut self,
        source: Source,
        length: u64,
        progress: &mut Progress,
    ) -> Result<(), HttpError> {
        // The limit is for silence from here on, not for the size of the body.
        if length > 0 {
            self.restart_deadline();
        }
        let mut offset = 0;
        while offset < length {
            self.check_cancel()?;
            let len = usize::try_from(length - offset).map_or(CHUNK, |left| left.min(CHUNK));
            // SAFETY: the previous write was waited for, and the slice is dropped before the
            // next one starts.
            let buffer = unsafe { &mut self.context.write_buffer()[..len] };
            source
                .read_at(buffer, offset)
                .map_err(|_| HttpErrorKind::BodyFile)?;
            // SAFETY: the buffer belongs to the context, which outlives the pending write.
            unsafe {
                wh::WinHttpWriteData(
                    self.request.raw(),
                    Some(buffer.as_ptr().cast()),
                    len as u32,
                    std::ptr::null_mut(),
                )
            }
            .map_err(|e| failure(&e))?;
            let written = self.wait(progress, |event| match event {
                Event::Written(written) => Some(*written),
                _ => None,
            })?;
            if written != len {
                return Err(HttpErrorKind::ConnectionLost.into());
            }
            offset += len as u64;
            self.restart_deadline();
        }
        Ok(())
    }

    fn restart_deadline(&mut self) {
        self.deadline = Instant::now().checked_add(self.limit);
    }

    /// Blocks until the event `want` picks. An error, cancel or the deadline ends the wait.
    fn wait<T>(
        &mut self,
        progress: &mut Progress,
        want: impl Fn(&Event) -> Option<T>,
    ) -> Result<T, HttpError> {
        loop {
            let event = self.next(self.deadline)?;
            progress.note(&event);
            if let Some(found) = want(&event) {
                return Ok(found);
            }
        }
    }

    /// As [`Exchange::wait`], with a deadline of its own and no phases.
    pub(super) fn wait_for<T>(
        &mut self,
        deadline: Option<Instant>,
        want: impl Fn(&Event) -> Option<T>,
    ) -> Result<T, HttpError> {
        loop {
            if let Some(found) = want(&self.next(deadline)?) {
                return Ok(found);
            }
        }
    }

    fn next(&mut self, deadline: Option<Instant>) -> Result<Event, HttpError> {
        loop {
            let event = match deadline {
                Some(deadline) => self
                    .events
                    .recv_timeout(deadline.saturating_duration_since(Instant::now())),
                None => self.events.recv().map_err(RecvTimeoutError::from),
            };
            match event {
                Ok(Event::SecureFailure(flags)) => self.secure_flags |= flags,
                Ok(Event::Cancel) => return Err(HttpErrorKind::Cancelled.into()),
                Ok(Event::Failed(code)) => return Err(self.failed(code)),
                Ok(event) => return Ok(event),
                Err(RecvTimeoutError::Timeout) => return Err(HttpErrorKind::TimedOut.into()),
                // Not reachable: the context, which we hold, has a sender.
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(HttpErrorKind::Other.into());
                }
            }
        }
    }

    fn failed(&self, code: u32) -> HttpError {
        let mut error = HttpError::windows(code, self.secure_flags);
        if let HttpErrorKind::Certificate { certificate, .. } = &mut error.kind {
            *certificate = info::certificate(&self.request).map(Box::new);
        }
        error
    }

    fn head(&self, reused: bool, https: bool, mut timing: Timing) -> Result<Head, HttpError> {
        let request = &self.request;
        let status = response_text(request, wh::WINHTTP_QUERY_STATUS_CODE)?;
        let status = std::str::from_utf8(&status)
            .ok()
            .and_then(|status| status.parse().ok())
            .ok_or(HttpErrorKind::InvalidResponse)?;
        // On a reused connection WinHTTP repeats the times of the first request.
        if !reused {
            info::connection_times(request, &mut timing);
        }
        Ok(Head {
            status,
            reason: response_text(request, wh::WINHTTP_QUERY_STATUS_TEXT)?,
            version: version(request)?,
            headers: headers::response(request, headers::wire_query())?,
            reused,
            timing,
            server: info::server_address(request),
            tls: https.then(|| Tls {
                version: info::tls_version(request),
                certificate: info::certificate(request),
            }),
        })
    }
}

fn version(request: &Handle) -> Result<HttpVersion, HttpError> {
    let mut used = 0u32;
    // SAFETY: the option writes one DWORD.
    let read = unsafe {
        request.query(
            wh::WINHTTP_OPTION_HTTP_PROTOCOL_USED,
            (&raw mut used).cast(),
            size_of_val(&used),
        )
    };
    if read.is_ok() && used & wh::WINHTTP_PROTOCOL_FLAG_HTTP2 != 0 {
        return Ok(HttpVersion::Http2);
    }
    Ok(
        match response_text(request, wh::WINHTTP_QUERY_VERSION)?.as_slice() {
            b"HTTP/1.0" => HttpVersion::Http10,
            _ => HttpVersion::Http11,
        },
    )
}
