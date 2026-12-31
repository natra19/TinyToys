//! The network behind a trait, so that tests run without one. The real one is WinHTTP.

use std::sync::{Mutex, PoisonError};

use tt_win::http::{Cancel, Head, HttpError, Phase, Request, Response, Session};

/// A response being received.
pub(crate) trait Incoming {
    fn head(&self) -> &Head;
    /// The next part of the body; `None` at its end.
    fn chunk(&mut self) -> Result<Option<&[u8]>, HttpError>;
    /// Body bytes received, still encoded.
    fn received(&self) -> u64;
    /// From here on the server may be silent for as long as it likes, as in an event
    /// stream. Cancel still ends the wait at once.
    fn wait_without_limit(&mut self);
}

impl Incoming for Response {
    fn head(&self) -> &Head {
        Response::head(self)
    }

    fn chunk(&mut self) -> Result<Option<&[u8]>, HttpError> {
        Response::chunk(self)
    }

    fn received(&self) -> u64 {
        Response::received(self)
    }

    fn wait_without_limit(&mut self) {
        self.set_silence_limit(None);
    }
}

pub(crate) trait Transport: Send + Sync {
    /// One exchange, up to the response headers. Blocks.
    fn send(
        &self,
        request: &Request,
        cancel: &Cancel,
        phase: &mut dyn FnMut(Phase),
    ) -> Result<Box<dyn Incoming>, HttpError>;
}

/// The session is made at the first Send and closed with the window.
#[derive(Default)]
pub(crate) struct Windows {
    session: Mutex<Option<Session>>,
}

impl Windows {
    fn session(&self) -> Result<Session, HttpError> {
        let mut held = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = held.as_ref() {
            return Ok(session.clone());
        }
        let session = Session::new()?;
        *held = Some(session.clone());
        Ok(session)
    }
}

impl Transport for Windows {
    fn send(
        &self,
        request: &Request,
        cancel: &Cancel,
        phase: &mut dyn FnMut(Phase),
    ) -> Result<Box<dyn Incoming>, HttpError> {
        let response = self.session()?.send(request, cancel, phase)?;
        Ok(Box::new(response))
    }
}
