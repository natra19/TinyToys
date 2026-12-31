//! Redirect rules: method, body and which headers another origin does not get.

mod reference;

use thiserror::Error;

use crate::assemble::{HeaderSource, Origin, Url, Wire, WireBody, is_credential};
use crate::mask::Marked;

/// The shortest captured value that is looked for in a new address or body; a shorter one is
/// found by chance. What was built from its variable is followed whatever the length.
pub const MIN_SEARCHED: usize = 8;

/// The most redirects followed for one Send.
pub const MAX_REDIRECTS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("More than 10 redirects.")]
pub struct TooManyRedirects;

/// The next request of a chain.
#[derive(Clone, Debug)]
pub struct Redirect {
    pub wire: Wire,
    pub cross_origin: bool,
    /// Names of the credential and secret headers that were dropped.
    pub dropped: Vec<String>,
    /// Credentials of any kind stay behind: the chain says `secrets dropped`.
    pub secrets_dropped: bool,
    /// A kept body holds a secret or a tracked value and goes to another origin: ask before
    /// sending it.
    pub asks_about_body: bool,
    /// The new URL, of another origin, holds a tracked value: ask.
    pub asks_about_url: bool,
}

/// What follows a response. `None` means the response is the result: not a redirect, or
/// `Location` is missing or unusable. `followed` counts the redirects already followed.
pub fn follow(
    wire: &Wire,
    status: u16,
    location: Option<&str>,
    followed: usize,
    cookies: &dyn Fn(&Url) -> Option<String>,
) -> Result<Option<Redirect>, TooManyRedirects> {
    if !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(url) = location.and_then(|location| reference::resolve(wire, location)) else {
        return Ok(None);
    };
    if followed >= MAX_REDIRECTS {
        return Err(TooManyRedirects);
    }
    let cross_origin = is_other_origin(&wire.url.origin(), &url.origin());
    let becomes_get = match status {
        301 | 302 => wire.method == "POST",
        303 => wire.method != "HEAD",
        _ => false,
    };
    let mut next = wire.clone();
    next.url = url;
    if becomes_get {
        next.method = "GET".to_owned();
        next.body = WireBody::None;
        next.body_tracked = false;
        next.headers.retain(|header| {
            let name = header.name.expose().to_ascii_lowercase();
            !name.starts_with("content-")
        });
    }
    // The jar is asked again, and signatures are made again, for every hop.
    next.headers.retain(|header| {
        let from_jar = header.source == HeaderSource::Auto && header.is("Cookie");
        !from_jar && header.source != HeaderSource::Signed
    });

    let (dropped, secrets_dropped) = if cross_origin {
        drop_credentials(&mut next, wire)
    } else {
        (Vec::new(), false)
    };
    let asks_about_body = cross_origin && (next.body.has_secret() || next.body_tracked);
    // a short value is found in any address: only one long enough to be itself is searched for
    let asks_about_url = cross_origin
        && wire
            .tracked
            .at_least(MIN_SEARCHED)
            .mark(next.url.full().expose())
            .has_secret();
    next.add_cookie(cookies);
    Ok(Some(Redirect {
        wire: next,
        cross_origin,
        dropped,
        secrets_dropped,
        asks_about_body,
        asks_about_url,
    }))
}

/// Leaves behind everything of `previous` that must not reach another origin. Returns the names
/// of the dropped credential headers and whether any credential stays behind.
fn drop_credentials(next: &mut Wire, previous: &Wire) -> (Vec<String>, bool) {
    let api_key = previous.api_key_header.as_ref().map(Marked::expose);
    let mut dropped = Vec::new();
    next.headers.retain(|header| {
        let credential = header.source == HeaderSource::Auth
            || header.tracked
            || header.name.has_secret()
            || header.value.has_secret()
            || is_credential(header.name.expose())
            || api_key.is_some_and(|name| header.is(name))
            || header
                .name
                .expose()
                .to_ascii_lowercase()
                .starts_with("x-amz-");
        if credential {
            dropped.push(header.name.masked());
        }
        // `Host` names the old server; it is no secret.
        !credential && !header.is("Host")
    });
    let signed = previous
        .headers
        .iter()
        .any(|header| header.source == HeaderSource::Signed);
    let secrets_dropped = !dropped.is_empty() || signed || next.deferred.is_some();
    next.deferred = None;
    next.api_key_header = None;
    (dropped, secrets_dropped)
}

/// Scheme, host or port differ. `http` to `https` of one host on the default ports does not count.
pub fn is_other_origin(from: &Origin, to: &Origin) -> bool {
    let upgrade = !from.https && to.https && from.port == 80 && to.port == 443;
    from.host != to.host || (from != to && !upgrade)
}

#[cfg(test)]
mod tests;
