//! What came back: the response itself, where its body is kept, and how it is told.

pub(crate) mod body;
pub(crate) mod errors;
pub(crate) mod find;
pub(crate) mod show;

#[cfg(test)]
mod tests;

use std::time::Duration;

use tt_http::capture::{CaptureError, Captured};
use tt_http::mask::{Secrets, Sent};
use tt_win::http::HttpVersion;

use self::body::Bytes;

/// One redirect that was followed, secrets masked.
pub(crate) struct Hop {
    pub(crate) status: u16,
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) secrets_dropped: bool,
}

/// A finished exchange. Holds content: never print it.
pub(crate) struct Outcome {
    pub(crate) status: u16,
    pub(crate) reason: String,
    pub(crate) version: HttpVersion,
    pub(crate) headers: Vec<(String, String)>,
    /// Decoded, or as received when it could not be decoded.
    pub(crate) body: Bytes,
    /// `Couldn't decode …`, `The response is incomplete …`, a redirect that was not followed.
    pub(crate) notes: Vec<String>,
    /// Also said in `notes`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) truncated: bool,
    pub(crate) elapsed: Duration,
    pub(crate) chain: Vec<Hop>,
    /// The request whose answer this is.
    pub(crate) sent: Sent,
    /// The certificate was not checked.
    pub(crate) unchecked: bool,
    /// The secrets of the request: a copy that holds one is kept out of clipboard history.
    pub(crate) secrets: Secrets,
    /// Where the final response came from, after redirects.
    pub(crate) origin: tt_http::assemble::Origin,
    /// One per capture row of the request; applied by the window.
    pub(crate) captured: Vec<Result<Captured, CaptureError>>,
}

impl Outcome {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Whether this text must be copied with the exclusion formats.
    pub(crate) fn holds_secret(&self, text: &str) -> bool {
        self.secrets.mark(text).has_secret()
    }
}

/// `1.2 kB`, `48 MB`: decimal steps of 1024, as Windows shows sizes.
pub(crate) fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 3] = ["kB", "MB", "GB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 10.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `84 ms`, `2.4 s`.
pub(crate) fn time_text(time: Duration) -> String {
    let ms = time.as_millis();
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", time.as_secs_f64())
    }
}
