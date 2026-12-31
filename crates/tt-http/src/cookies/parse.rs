//! `Set-Cookie` and the storage rules that need only the request URL (RFC 6265bis 5.6, 5.7).

use std::net::Ipv4Addr;

use super::{Cookie, MAX_AGE, MAX_COOKIE, SameSite, date};
use crate::assemble::Url;

const MAX_ATTRIBUTE: usize = 1024;
/// A longer header is not looked at.
const MAX_HEADER: usize = 16 * 1024;
/// Second levels under which anyone can register, below a two-letter country code.
const PUBLIC_SECOND: [&str; 7] = ["ac", "co", "com", "edu", "gov", "net", "org"];

/// What a request URL contributes.
pub(super) struct Target {
    pub(super) host: String,
    pub(super) path: String,
    pub(super) secure: bool,
}

impl Target {
    pub(super) fn of(url: &Url) -> Self {
        let origin = url.origin();
        let target = url.target();
        let path = target.expose().split('?').next().unwrap_or("/").to_owned();
        let secure = origin.https || is_loopback(&origin.host);
        Self {
            host: origin.host,
            path,
            secure,
        }
    }
}

fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host == "[::1]"
        || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_ip(host: &str) -> bool {
    host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok()
}

fn is_public_suffix(domain: &str) -> bool {
    match domain.rsplit_once('.') {
        None => true,
        Some((second, top)) => top.is_empty() || top.len() == 2 && PUBLIC_SECOND.contains(&second),
    }
}

/// RFC 6265bis 5.1.3.
pub(super) fn domain_match(host: &str, domain: &str) -> bool {
    host == domain
        || !is_ip(host)
            && host
                .strip_suffix(domain)
                .is_some_and(|rest| rest.ends_with('.'))
}

fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t'])
}

/// The name and value of a `Set-Cookie` value, or `None` if it is to be ignored.
pub fn name_value(header: &str) -> Option<(&str, &str)> {
    if header.len() > MAX_HEADER || header.chars().any(|c| c.is_ascii_control() && c != '\t') {
        return None;
    }
    let pair = header.split(';').next().unwrap_or(header);
    let (name, value) = match pair.split_once('=') {
        Some((name, value)) => (trim(name), trim(value)),
        None => ("", trim(pair)),
    };
    let empty = name.is_empty() && value.is_empty();
    (!empty && name.len() + value.len() <= MAX_COOKIE).then_some((name, value))
}

#[derive(Default)]
struct Attributes {
    domain: String,
    path: Option<String>,
    max_age: Option<i64>,
    expires: Option<i64>,
    secure: bool,
    http_only: bool,
    same_site: SameSite,
}

fn attributes(header: &str, now: i64) -> Attributes {
    let mut found = Attributes::default();
    let limit = now.saturating_add(MAX_AGE);
    for attribute in header.split(';').skip(1) {
        let (name, value) = attribute.split_once('=').unwrap_or((attribute, ""));
        let (name, value) = (trim(name).to_ascii_lowercase(), trim(value));
        if value.len() > MAX_ATTRIBUTE {
            continue;
        }
        match name.as_str() {
            "domain" => {
                found.domain = value
                    .strip_prefix('.')
                    .unwrap_or(value)
                    .to_ascii_lowercase();
            }
            // Anything else than an absolute path means the default path.
            "path" => found.path = Some(value.to_owned()).filter(|p| p.starts_with('/')),
            "max-age" => {
                if let Some(seconds) = delta(value) {
                    found.max_age = Some(if seconds <= 0 {
                        i64::MIN
                    } else {
                        now.saturating_add(seconds).min(limit)
                    });
                }
            }
            "expires" => {
                if let Some(at) = date::parse(value) {
                    found.expires = Some(at.min(limit));
                }
            }
            "secure" => found.secure = true,
            "httponly" => found.http_only = true,
            "samesite" => {
                found.same_site = match value.to_ascii_lowercase().as_str() {
                    "none" => SameSite::None,
                    "lax" => SameSite::Lax,
                    "strict" => SameSite::Strict,
                    _ => SameSite::Default,
                };
            }
            _ => {}
        }
    }
    found
}

fn delta(value: &str) -> Option<i64> {
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let beyond = if value.starts_with('-') {
        i64::MIN
    } else {
        i64::MAX
    };
    Some(value.parse().unwrap_or(beyond))
}

/// RFC 6265bis 5.1.4.
fn default_path(path: &str) -> String {
    match path.rfind('/') {
        Some(at) if at > 0 && path.starts_with('/') => path[..at].to_owned(),
        _ => "/".to_owned(),
    }
}

/// The cookie a response of `url` sets, or `None` if it is refused. It may be expired already,
/// which deletes the stored one.
pub fn parse(url: &Url, header: &str, now: i64) -> Option<Cookie> {
    parse_for(Target::of(url), header, now)
}

pub(super) fn parse_for(target: Target, header: &str, now: i64) -> Option<Cookie> {
    let (name, value) = name_value(header)?;
    let found = attributes(header, now);
    let mut domain = found.domain;
    if !domain.is_ascii() {
        return None;
    }
    if !domain.is_empty() && (is_public_suffix(&domain) || is_ip(&target.host)) {
        if domain != target.host {
            return None;
        }
        domain.clear();
    }
    let host_only = domain.is_empty();
    if !host_only && !domain_match(&target.host, &domain) {
        return None;
    }
    let explicit_root = found.path.as_deref() == Some("/");
    let lower = if name.is_empty() { value } else { name }.to_ascii_lowercase();
    let secure_prefix = lower.starts_with("__secure-");
    let host_prefix = lower.starts_with("__host-");
    if found.secure && !target.secure
        || found.same_site == SameSite::None && !found.secure
        || name.is_empty() && (secure_prefix || host_prefix)
        || secure_prefix && !found.secure
        || host_prefix && !(found.secure && host_only && explicit_root)
    {
        return None;
    }
    Some(Cookie {
        name: name.to_owned(),
        value: value.to_owned(),
        domain: if host_only { target.host } else { domain },
        path: found.path.unwrap_or_else(|| default_path(&target.path)),
        host_only,
        secure: found.secure,
        http_only: found.http_only,
        same_site: found.same_site,
        expires: found.max_age.or(found.expires),
        created: now,
        updated: now,
    })
}
