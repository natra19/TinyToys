//! What `tt-http` needs from Windows, and the two sources of values it takes from its caller.

use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tt_http::store::local::Protector;
use tt_http::store::{RecycleBin, Recycled};

/// DPAPI for the current user.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dpapi;

impl Protector for Dpapi {
    fn protect(&self, plain: &[u8]) -> io::Result<Vec<u8>> {
        tt_win::dpapi::protect(plain)
    }

    fn unprotect(&self, protected: &[u8]) -> io::Result<Vec<u8>> {
        tt_win::dpapi::unprotect(protected)
    }
}

/// The Recycle Bin, for deleting collection files.
pub(crate) struct Bin;

impl RecycleBin for Bin {
    fn recycle(&self, path: &Path) -> io::Result<Recycled> {
        tt_win::recycle::recycle(path).map(|done| match done {
            tt_win::recycle::Recycle::Recycled => Recycled::Recycled,
            tt_win::recycle::Recycle::NotPossible => Recycled::NotPossible,
        })
    }
}

/// Fresh random bytes from Windows. Zeros if Windows has none, which it does not report in
/// practice: the values are only UUIDs and multipart boundaries;
/// see [`secret_random`] for the others.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    if getrandom::fill(&mut bytes).is_err() {
        tracing::warn!("no random bytes");
    }
    bytes
}

/// Random bytes for what must not be guessed: `None` rather than zeros.
pub(crate) fn secret_random<const N: usize>() -> Option<[u8; N]> {
    #[cfg(test)]
    if NO_RANDOM.get() {
        return None;
    }
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
thread_local! {
    /// A test stands in for a Windows without random bytes.
    pub(crate) static NO_RANDOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A multipart boundary, new for every Send.
pub(crate) fn boundary() -> String {
    tt_http::multipart::boundary(random())
}

/// Unix time in milliseconds.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}
