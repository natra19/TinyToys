//! One token request of OAuth 2: one exchange, never a redirect, no cookies, nothing kept of
//! it but the answer the caller reads.

use std::time::Duration;

use tt_http::assemble::{Wire, WireBody};
use tt_http::decode::Decoder;
use tt_win::http::{BodyPart, Cancel, Certificates, HttpError, Proxy, Request};

use super::timeline::Trace;
use super::transport::Transport;
use crate::response::errors::{Failure, describe};

/// The most that is read of an answer.
const LIMIT: u64 = 64 * 1024;

/// How the request reaches the server.
pub(crate) struct Route {
    pub(crate) proxy: Proxy,
    pub(crate) certificates: Certificates,
    pub(crate) timeout: Duration,
}

/// The status and the decoded body.
pub(crate) fn send(
    transport: &dyn Transport,
    wire: &Wire,
    route: Route,
    cancel: &Cancel,
    trace: &Trace,
) -> Result<(u16, Vec<u8>), Failure> {
    trace.begin("Token request", &wire.method, wire.url.full().masked());
    let timeout = route.timeout.as_secs();
    let result = exchange(transport, wire, route, cancel, trace);
    match &result {
        Ok(_) => trace.end_exchange(),
        Err(failure) => {
            trace.fail(&describe(failure, timeout).sentence, cancel.is_cancelled());
        }
    }
    result
}

fn exchange(
    transport: &dyn Transport,
    wire: &Wire,
    route: Route,
    cancel: &Cancel,
    trace: &Trace,
) -> Result<(u16, Vec<u8>), Failure> {
    let origin = wire.url.origin();
    let mut request = Request::new(origin.https, origin.host, origin.port);
    request.method = wire.method.clone();
    request.target = wire.url.target().expose().to_owned();
    request.headers = wire
        .headers
        .iter()
        .map(|h| (h.name.expose().to_owned(), h.value.expose().to_owned()))
        .collect();
    if let WireBody::Text(text) = &wire.body {
        request.body = vec![BodyPart::Bytes(text.expose().as_bytes().to_vec())];
    }
    request.proxy = route.proxy;
    request.certificates = route.certificates;
    request.timeout = route.timeout;
    let headers = request.headers.len();
    let mut response = transport
        .send(&request, cancel, &mut |phase| trace.phase(phase, headers))
        .map_err(Failure::Http)?;
    trace.head(response.head());
    let status = response.head().status;
    let encodings: Vec<String> = response
        .head()
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(b"Content-Encoding"))
        .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
        .collect();
    let mut decoder =
        Decoder::new(encodings.iter().map(String::as_str), LIMIT).map_err(|_| Failure::TooLarge)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().map_err(Failure::Http)? {
        decoder
            .push(chunk, &mut |piece| body.extend_from_slice(piece))
            .map_err(|_| Failure::TooLarge)?;
        if cancel.is_cancelled() {
            return Err(Failure::Http(HttpError::from(
                tt_win::http::HttpErrorKind::Cancelled,
            )));
        }
    }
    decoder
        .finish(&mut |piece| body.extend_from_slice(piece))
        .map_err(|_| Failure::TooLarge)?;
    Ok((status, body))
}
