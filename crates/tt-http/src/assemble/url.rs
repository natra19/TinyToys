//! Method and URL: defaults, positional encoding of inserted values, and the parts of a URL.

use std::fmt;

use super::AssembleError;
use crate::mask::{Marked, needs_url_encoding, percent};
use crate::vars::Resolver;

/// Scheme, host and port: what decides whether credentials may follow.
#[derive(Clone, PartialEq, Eq)]
pub struct Origin {
    pub https: bool,
    /// Lower case.
    pub host: String,
    pub port: u16,
}

/// The host may come from a secret variable.
impl fmt::Debug for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.https { "https" } else { "http" };
        write!(f, "Origin({scheme}, port {})", self.port)
    }
}

/// An absolute http or https URL as it is sent. `Debug` hides secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Url {
    scheme: Marked,
    https: bool,
    authority: Marked,
    /// Path and query; empty or starting with `/` or `?`.
    path_and_query: Marked,
}

impl fmt::Debug for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.full().masked(), f)
    }
}

impl Url {
    pub fn full(&self) -> Marked {
        let mut out = self.scheme.clone();
        out.push_str("://");
        out.push(&self.authority);
        out.push(&self.target());
        out
    }

    /// The request target: path and query, at least `/`.
    pub fn target(&self) -> Marked {
        let mut out = Marked::default();
        if !self.path_and_query.expose().starts_with('/') {
            out.push_str("/");
        }
        out.push(&self.path_and_query);
        out
    }

    /// Host and port as written.
    pub fn authority(&self) -> &Marked {
        &self.authority
    }

    pub fn is_https(&self) -> bool {
        self.https
    }

    pub fn origin(&self) -> Origin {
        let (host, port) = split_port(self.authority.expose());
        Origin {
            https: self.https,
            host: host.to_lowercase(),
            port: port
                .and_then(|port| port.parse().ok())
                .unwrap_or(if self.https { 443 } else { 80 }),
        }
    }

    /// Appends `name=value` to the query, both encoded as data.
    pub(crate) fn append_query(&mut self, name: &Marked, value: &Marked) {
        let encode = |text: &str| percent(text, |b| !crate::mask::is_unreserved(b));
        let text = self.path_and_query.expose();
        let separator = if !text.contains('?') {
            "?"
        } else if text.ends_with(['?', '&']) {
            ""
        } else {
            "&"
        };
        if self.path_and_query.is_empty() {
            self.path_and_query.push_str("/");
        }
        self.path_and_query.push_str(separator);
        self.path_and_query.push(&name.map(encode));
        self.path_and_query.push_str("=");
        self.path_and_query.push(&value.map(encode));
    }

    /// Whether the query already has a parameter of this name, as typed or encoded.
    pub(crate) fn has_query(&self, name: &str) -> bool {
        let encoded = percent(name, |b| !crate::mask::is_unreserved(b));
        let text = self.path_and_query.expose();
        text.split_once('?').is_some_and(|(_, query)| {
            query.split('&').any(|pair| {
                let key = pair.split('=').next().unwrap_or(pair);
                key == name || key == encoded
            })
        })
    }

    /// Adds the default scheme, drops the fragment, checks the authority, rewrites the path as
    /// Windows would and encodes what a URL cannot carry. Existing `%xx` stays.
    pub(crate) fn parse(text: &Marked) -> Result<Self, AssembleError> {
        let raw = text.expose();
        let start = raw.len() - raw.trim_start().len();
        let end = raw.trim_end().len().max(start);
        let end = raw[start..end].find('#').map_or(end, |at| start + at);
        let text = text.slice(start..end);
        let raw = text.expose();

        let (scheme, https, rest) = match scheme_end(raw) {
            Some(at) => {
                let name = &raw[..at];
                let https = name.eq_ignore_ascii_case("https");
                if !https && !name.eq_ignore_ascii_case("http") {
                    return Err(AssembleError::Scheme);
                }
                (text.slice(0..at), https, text.slice(at + 3..text.len()))
            }
            None => {
                let lower = raw.to_ascii_lowercase();
                if lower.starts_with("http:") || lower.starts_with("https:") {
                    return Err(AssembleError::InvalidUrl);
                }
                let https = !is_local(raw);
                let scheme = if https { "https" } else { "http" };
                (Marked::plain(scheme), https, text.clone())
            }
        };
        let split = rest.expose().find(['/', '?']).unwrap_or(rest.len());
        let authority = rest.slice(0..split);
        check_authority(authority.expose())?;
        let path_and_query = as_windows_sends(&rest.slice(split..rest.len()))
            .map(|text| percent(text, needs_url_encoding));
        Ok(Self {
            scheme,
            https,
            authority,
            path_and_query,
        })
    }
}

/// Windows rewrites a path on the way out and cannot be told not to, so the same is done here:
/// what is shown and signed is then what is sent. A `\` becomes `/`, and `.` and `..` segments
/// are resolved, except in a path that begins with one, which stays as typed. `%2e` is not a
/// dot, and the query is left alone.
fn as_windows_sends(path_and_query: &Marked) -> Marked {
    let text = path_and_query.expose();
    let end = text.find('?').unwrap_or(text.len());
    let path = path_and_query
        .slice(0..end)
        .map(|part| part.replace('\\', "/"));
    let mut out = without_dot_segments(&path);
    out.push(&path_and_query.slice(end..text.len()));
    out
}

fn without_dot_segments(path: &Marked) -> Marked {
    let is_dot = |segment: &str| segment == "." || segment == "..";
    let Some(below_root) = path.expose().strip_prefix('/') else {
        return path.clone();
    };
    if below_root.split('/').next().is_some_and(is_dot) {
        return path.clone();
    }
    let mut kept = Vec::new();
    let mut start = 1;
    let mut segments = below_root.split('/').peekable();
    while let Some(segment) = segments.next() {
        let range = start..start + segment.len();
        start = range.end + 1;
        if !is_dot(segment) {
            kept.push(range);
            continue;
        }
        if segment == ".." {
            kept.pop();
        }
        // A dot segment at the end leaves its `/`.
        if segments.peek().is_none() {
            kept.push(range.start..range.start);
        }
    }
    let mut out = Marked::default();
    for range in kept {
        // With the `/` before it as it was, so that a secret holding one stays one span.
        out.push(&path.slice(range.start - 1..range.end));
    }
    out
}

/// The length of the scheme if the text starts with `scheme://`.
fn scheme_end(text: &str) -> Option<usize> {
    let at = text.find("://")?;
    let name = &text[..at];
    let valid = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(at)
}

fn is_local(text: &str) -> bool {
    let authority = text.split(['/', '?']).next().unwrap_or(text);
    let (host, _) = split_port(authority);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
}

fn split_port(authority: &str) -> (&str, Option<&str>) {
    let after_host = if authority.starts_with('[') {
        authority.find(']').map_or(authority.len(), |at| at + 1)
    } else {
        authority.find(':').unwrap_or(authority.len())
    };
    let (host, rest) = authority.split_at(after_host);
    (host, rest.strip_prefix(':'))
}

fn check_authority(authority: &str) -> Result<(), AssembleError> {
    if authority.contains('@') {
        return Err(AssembleError::UserInfo);
    }
    let (host, port) = split_port(authority);
    let forbidden = |c: char| c.is_control() || c.is_whitespace() || "\"<>\\^`|*".contains(c);
    let port_is_valid = match port {
        Some(port) => {
            port.is_empty()
                || port.bytes().all(|b| b.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|port| port != 0)
        }
        // Text after `]` that is not a port.
        None => !host.starts_with('[') || host.len() == authority.len() && host.ends_with(']'),
    };
    if host.is_empty() || authority.contains(forbidden) || !port_is_valid {
        return Err(AssembleError::InvalidUrl);
    }
    Ok(())
}

/// Where in the URL the template stands.
#[derive(Clone, Copy)]
enum Position {
    Path,
    Name,
    Value,
}

impl Position {
    fn after(mut self, text: &str) -> Self {
        for c in text.chars() {
            self = match (self, c) {
                (Self::Path, '?') | (Self::Name | Self::Value, '&') => Self::Name,
                (Self::Name, '=') => Self::Value,
                _ => self,
            };
        }
        self
    }

    fn encode(self, text: &str) -> String {
        percent(text, |b| match self {
            Self::Path => matches!(b, b'?' | b'#'),
            Self::Name => matches!(b, b'&' | b'#' | b'='),
            Self::Value => matches!(b, b'&' | b'#'),
        })
    }
}

/// Fills the variables into the URL. A value after the start cannot begin the query, the
/// fragment or another parameter; a value at the very start (a base URL) is untouched.
pub(crate) fn build(resolver: &mut Resolver, template: &str) -> Result<Url, AssembleError> {
    let mut text = Marked::default();
    let mut position = Position::Path;
    for (inserted, part) in resolver.parts(template.trim())? {
        if inserted && !text.is_empty() {
            text.push(&part.map(|value| position.encode(value)));
        } else {
            position = position.after(part.expose());
            text.push(&part);
        }
    }
    Url::parse(&text)
}

#[cfg(test)]
mod tests;
