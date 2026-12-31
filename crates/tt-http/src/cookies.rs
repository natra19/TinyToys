//! Cookies, following RFC 6265bis (draft 20) as far as a client without a browser needs.
//!
//! There is no browsing context, so `SameSite` is only kept (`None` still needs `Secure`, as in
//! browsers) and `HttpOnly` changes nothing. There is no public suffix list: a `Domain` wider
//! than the request host is refused only when it has no dot, or looks like a country's second
//! level (`co.uk`, `com.vn`); other shared suffixes such as `github.io` are accepted. Jars are kept apart per collection and environment, which bounds what a
//! hostile host can plant. Loopback hosts count as secure, as in browsers and curl.
//!
//! Cookies are secrets: `Debug` shows no value, and nothing here logs.

mod date;
mod parse;
pub mod paste;
mod store;

pub use parse::{name_value, parse};
pub use store::{JarKey, Jars};

use serde::{Deserialize, Serialize};

use crate::assemble::Url;
use parse::Target;

/// Name and value together.
pub const MAX_COOKIE: usize = 4096;
/// Cookies of one jar. Each jar has its own limit, so one cannot push out another's.
pub const MAX_PER_JAR: usize = 600;
/// Cookies of one domain in one jar.
pub const MAX_PER_DOMAIN: usize = 180;
/// The longest life a server can ask for (400 days).
pub const MAX_AGE: i64 = 400 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SameSite {
    #[default]
    Default,
    None,
    Lax,
    Strict,
}

/// One stored cookie. Times are Unix seconds.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Lower case, without a leading dot.
    pub domain: String,
    pub path: String,
    /// Sent only to `domain` itself, not to its subdomains.
    pub host_only: bool,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// `None` for a session cookie, which is kept until deleted.
    pub expires: Option<i64>,
    pub created: i64,
    /// When it was last set; the oldest go first when a jar is full.
    pub updated: i64,
}

impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cookie(..)")
    }
}

impl Cookie {
    /// Whether the jar puts it into the `Cookie` header of a request to `url`.
    pub fn sent_to(&self, url: &Url, now: i64) -> bool {
        let target = Target::of(url);
        self.on(&target.host)
            && store::path_match(&target.path, &self.path)
            && (!self.secure || target.secure)
            && !(self.name.is_empty() && self.value.is_empty())
            && !self.is_expired(now)
    }

    /// Whether `host` is one it belongs to, whatever the path.
    pub fn on(&self, host: &str) -> bool {
        if self.host_only {
            host == self.domain
        } else {
            parse::domain_match(host, &self.domain)
        }
    }

    pub fn is_expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|at| at <= now)
    }
}

#[cfg(test)]
mod tests;
