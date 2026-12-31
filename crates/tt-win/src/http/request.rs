//! What one exchange sends, and the checks that keep it from breaking out of its place.

use std::fs::File;
use std::time::Duration;

use super::error::{HttpError, HttpErrorKind};

/// The largest request body: 2 GiB.
pub const MAX_BODY: u64 = 1 << 31;

/// Headers Windows sends at most once; it joins or keeps apart all others.
const ONCE: [&str; 11] = [
    "Authorization",
    "Content-Type",
    "Date",
    "From",
    "Host",
    "If-Modified-Since",
    "Max-Forwards",
    "Proxy-Authorization",
    "Range",
    "Referer",
    "User-Agent",
];

/// A piece of the body. The pieces are sent one after another.
pub enum BodyPart {
    Bytes(Vec<u8>),
    /// Sent from the start to the length it has when the request begins.
    File(File),
}

#[derive(Clone, PartialEq, Eq, Default)]
pub enum Proxy {
    /// Windows' settings, PAC included.
    #[default]
    System,
    None,
    /// `host:port` or `http://host:port`, an IPv6 address in brackets. Anything else is refused.
    Manual(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Certificates {
    #[default]
    Check,
    /// Accept any certificate. The exchange gets a session of its own, closed with it.
    Ignore,
}

/// Holds content and has no `Debug` on purpose.
pub struct Request {
    pub method: String,
    pub https: bool,
    /// As in the URL; an IPv6 address keeps its brackets.
    pub host: String,
    pub port: u16,
    /// Path and query, starting with `/`, already percent-encoded. No fragment. Windows
    /// rewrites `\` and dot segments of the path, so a caller that shows or signs the target
    /// does that first (`tt-http` assembly does).
    pub target: String,
    /// Sent in this order, duplicates kept. Values go out as UTF-8.
    pub headers: Vec<(String, String)>,
    /// Empty for no body.
    pub body: Vec<BodyPart>,
    pub proxy: Proxy,
    pub certificates: Certificates,
    /// The thumbprint of the certificate of the user's store to offer
    /// ([`crate::cert_store::list`]); `None` offers none. Such an exchange gets a session of its
    /// own, closed with it.
    pub client_certificate: Option<String>,
    /// Offer HTTP/2; off means HTTP/1.1.
    pub http2: bool,
    /// The time until the response headers, and the first silence limit of the body. While a
    /// body is going out it counts from the last part that got through, and anew after the
    /// last one.
    pub timeout: Duration,
}

impl Request {
    /// A `GET` of `/` with the defaults: checked certificates, system proxy, 30 s.
    pub fn new(https: bool, host: impl Into<String>, port: u16) -> Self {
        Self {
            method: "GET".to_owned(),
            https,
            host: host.into(),
            port,
            target: "/".to_owned(),
            headers: Vec::new(),
            body: Vec::new(),
            proxy: Proxy::System,
            certificates: Certificates::Check,
            client_certificate: None,
            http2: true,
            timeout: Duration::from_secs(30),
        }
    }

    pub(super) fn check(&self) -> Result<(), HttpError> {
        if !is_token(&self.method) || self.method.eq_ignore_ascii_case("CONNECT") {
            return Err(HttpErrorKind::InvalidMethod.into());
        }
        let host_breaks = |c: char| c.is_control() || c.is_whitespace() || "/\\?#@".contains(c);
        let target_is_clean = self.target.starts_with('/')
            && self
                .target
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b'#');
        if self.host.is_empty() || self.host.contains(host_breaks) || !target_is_clean {
            return Err(HttpErrorKind::InvalidUrl.into());
        }
        if let Proxy::Manual(address) = &self.proxy
            && proxy_server(address).is_none()
        {
            return Err(HttpErrorKind::InvalidProxy.into());
        }
        for (index, (name, value)) in self.headers.iter().enumerate() {
            // Windows frames the body itself: either of these would let it be read otherwise.
            let framing = name.eq_ignore_ascii_case("Transfer-Encoding")
                || name.eq_ignore_ascii_case("Content-Length");
            if !is_token(name) || framing || value.contains(['\r', '\n', '\0']) {
                return Err(HttpErrorKind::InvalidHeader(index).into());
            }
            // Windows would refuse these only while sending, without saying which.
            let again = self.headers[..index]
                .iter()
                .any(|(earlier, _)| earlier.eq_ignore_ascii_case(name));
            if again && ONCE.iter().any(|once| once.eq_ignore_ascii_case(name)) {
                return Err(HttpErrorKind::HeaderTwice(index).into());
            }
        }
        Ok(())
    }
}

/// The `host:port` of a manual proxy, or `None` for anything else.
///
/// Windows reads far more in this place (`socks=…`, `https=…`, lists, user names), and a
/// request whose scheme no entry names goes **directly** to the server. So only the one form
/// that cannot be read as anything else gets through.
pub(super) fn proxy_server(address: &str) -> Option<&str> {
    let server = match address.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("http://") => &address[7..],
        _ => address,
    };
    let (host, port) = server.rsplit_once(':')?;
    let host_is_plain = match host.strip_prefix('[') {
        Some(rest) => rest
            .strip_suffix(']')
            .is_some_and(|ip| ip.parse::<std::net::Ipv6Addr>().is_ok()),
        None => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        }
    };
    let port_is_valid =
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0);
    (host_is_plain && port_is_valid).then_some(server)
}

/// An RFC 9110 token.
fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}
