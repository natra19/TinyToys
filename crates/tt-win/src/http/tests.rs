//! Loopback tests only: every server listens on 127.0.0.1, port 0.

use std::time::Duration;

use super::*;

mod cancel;
mod errors;
mod exchange;
mod internet;
mod proxy;
mod server;
mod tls;
mod transfer;
mod upload;

pub(super) fn request(port: u16, target: &str) -> Request {
    let mut request = Request::new(false, "127.0.0.1", port);
    request.target = target.to_owned();
    // The user's proxy settings have no part in these tests.
    request.proxy = Proxy::None;
    request.timeout = Duration::from_secs(20);
    request
}

pub(super) fn tls_request(port: u16) -> Request {
    let mut request = request(port, "/");
    request.https = true;
    request
}

pub(super) fn send(session: &Session, request: &Request) -> Result<Response, HttpError> {
    session.send(request, &Cancel::new(), &mut |_| {})
}

pub(super) fn body(response: &mut Response) -> Result<Vec<u8>, HttpError> {
    let mut all = Vec::new();
    while let Some(chunk) = response.chunk()? {
        all.extend_from_slice(chunk);
    }
    Ok(all)
}

pub(super) fn kind(result: Result<Response, HttpError>) -> HttpErrorKind {
    match result {
        Ok(response) => panic!("answered with {}", response.head().status),
        Err(error) => error.kind,
    }
}

/// Waits until WinHTTP has given back every request context made with `cancel`.
pub(super) fn assert_contexts_freed(cancel: &Cancel) {
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::sync::Arc::strong_count(&cancel.contexts) > 1 {
        assert!(
            std::time::Instant::now() < until,
            "a request context was not freed"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
