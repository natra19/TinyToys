//! The HTTP transport over asynchronous WinHTTP: one call is one exchange.
//!
//! Nothing is done on the caller's behalf: no redirects, cookies, authentication, client
//! certificate or decompression. Proxy `System` is resolved by WinHTTP inside the
//! asynchronous send, so cancel also covers it. Nothing here logs.
//!
//! The thread that calls [`Session::send`] and [`Response::chunk`] is the only one that calls
//! WinHTTP for that request; the status callback only posts events to it. Cancel is one more
//! event, so no handle is ever closed under another thread's feet.

mod body;
mod callback;
mod cancel;
mod error;
mod exchange;
mod handle;
mod headers;
mod info;
mod options;
mod request;
mod response;
mod session;

pub use cancel::Cancel;
pub use error::{CertificateProblems, HttpError, HttpErrorKind};
pub use info::{Certificate, Timing, Tls, TlsVersion};
pub use request::{BodyPart, Certificates, MAX_BODY, Proxy, Request};
pub use response::{Head, HttpVersion, Phase, Response};
pub use session::Session;

#[cfg(test)]
mod tests;
