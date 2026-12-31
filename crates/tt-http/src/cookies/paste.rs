//! Cookies the user pastes: a `Cookie` header, `Set-Cookie` lines, rows of the Cookies table of
//! a browser's developer tools, or the JSON of a cookie exporter. Pure: nothing is read from a
//! browser. No problem text holds a value.

use serde_json::Value;

use super::parse::{Target, parse_for};
use super::{Cookie, MAX_AGE, MAX_COOKIE, MAX_PER_JAR, SameSite, date};

/// Longer text is not looked at.
const MAX_TEXT: usize = 1024 * 1024;
const MAX_PROBLEMS: usize = 20;
/// Of a name, in a problem.
const NAMED: usize = 40;
pub const NO_HOST: &str = "Say which host these are for.";

/// What was understood.
#[derive(Default)]
pub struct Pasted {
    pub cookies: Vec<Cookie>,
    /// One sentence for each thing left out.
    pub problems: Vec<String>,
}

/// A cookie as a source describes it, before the rules.
#[derive(Default)]
struct Found {
    name: String,
    value: String,
    /// With its leading dot, if the source wrote one.
    domain: String,
    path: String,
    expires: Option<i64>,
    secure: bool,
    http_only: bool,
    host_only: Option<bool>,
    same_site: SameSite,
}

/// Whether text pasted into a cell of the table is more than a value: it opens the preview.
pub fn looks_like_cookies(text: &str) -> bool {
    let text = text.trim();
    let starts = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    starts("cookie:")
        || starts("set-cookie:")
        || text.contains('\t')
        || text.starts_with("[{")
        || text.starts_with('{') && text.contains("\"cookies\"")
        || text.contains("; ") && text.split("; ").all(|pair| pair.contains('='))
}

/// Reads `text`. `host` is for the cookies that name no domain.
pub fn read(text: &str, host: &str, now: i64) -> Pasted {
    let mut out = Pasted::default();
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return out;
    }
    if text.len() > MAX_TEXT {
        out.problem("That is too much text to read as cookies.".to_owned());
        return out;
    }
    let host = host.trim().trim_start_matches('.').to_ascii_lowercase();
    let host = (!host.is_empty() && !host.contains([' ', '/', ';', '=', '?', '#']))
        .then_some(host.as_str());
    if text.starts_with('[') || text.starts_with('{') {
        json(&mut out, text, host, now);
    } else if text.lines().any(|line| line.contains('\t')) {
        table(&mut out, text, host, now);
    } else {
        lines(&mut out, text, host, now);
    }
    out
}

impl Pasted {
    fn problem(&mut self, sentence: String) {
        if self.problems.len() < MAX_PROBLEMS && !self.problems.contains(&sentence) {
            self.problems.push(sentence);
        }
    }

    /// Applies the rules of the jar; a cookie of the same place pasted earlier gives way.
    fn take(&mut self, found: Found, host: Option<&str>, now: i64) {
        let shown: String = found.name.chars().take(NAMED).collect();
        match made(found, host, now) {
            Ok(cookie) => {
                self.cookies.retain(|old| {
                    !(old.name == cookie.name
                        && old.domain == cookie.domain
                        && old.host_only == cookie.host_only
                        && old.path == cookie.path)
                });
                if self.cookies.len() < MAX_PER_JAR {
                    self.cookies.push(cookie);
                } else {
                    self.problem(format!("Only the first {MAX_PER_JAR} cookies are taken."));
                }
            }
            Err(NO_HOST) => self.problem(NO_HOST.to_owned()),
            Err(reason) => self.problem(format!("{shown}: {reason}")),
        }
    }
}

fn made(found: Found, host: Option<&str>, now: i64) -> Result<Cookie, &'static str> {
    let Found {
        name, value, path, ..
    } = found;
    if name.is_empty() {
        return Err("a cookie needs a name.");
    }
    if name.len() + value.len() > MAX_COOKIE {
        return Err("larger than 4 KB.");
    }
    let odd = |text: &str| text.chars().any(|c| c.is_control() || c == ';');
    if odd(&name) || odd(&value) || name.contains('=') {
        return Err("holds a character a Cookie header can't carry.");
    }
    if found.expires.is_some_and(|at| at <= now) {
        return Err("already expired.");
    }
    let dotted = found.domain.starts_with('.');
    let domain = found.domain.trim_start_matches('.').to_ascii_lowercase();
    let host_only = found.host_only.unwrap_or(!dotted);
    let (domain, host_only) = if domain.is_empty() {
        (host.ok_or(NO_HOST)?.to_owned(), true)
    } else {
        (domain, host_only)
    };
    let lower = name.to_ascii_lowercase();
    let secure = found.secure || lower.starts_with("__secure-") || lower.starts_with("__host-");
    let path = if path.starts_with('/') {
        path
    } else {
        "/".to_owned()
    };
    if lower.starts_with("__host-") && !(host_only && path == "/") {
        return Err("a __Host- cookie has path / and no Domain.");
    }
    Ok(Cookie {
        name,
        value,
        domain,
        path,
        host_only,
        secure,
        http_only: found.http_only,
        same_site: found.same_site,
        expires: found.expires.map(|at| at.min(now.saturating_add(MAX_AGE))),
        created: now,
        updated: now,
    })
}

/// A header value split at the `;` outside quotes.
fn pairs(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut quoted) = (0, false);
    for (at, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}

/// `; Path=/`, `; HttpOnly` and the like: the line sets one cookie.
fn has_attributes(line: &str) -> bool {
    pairs(line).iter().skip(1).any(|part| {
        let name = part.split('=').next().unwrap_or("").trim();
        [
            "path", "domain", "expires", "max-age", "secure", "httponly", "samesite",
        ]
        .iter()
        .any(|attribute| name.eq_ignore_ascii_case(attribute))
    })
}

fn after<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let start = line.get(..prefix.len())?;
    start
        .eq_ignore_ascii_case(prefix)
        .then(|| line[prefix.len()..].trim_start())
}

/// `Cookie` headers and `Set-Cookie` lines, with or without their names.
fn lines(out: &mut Pasted, text: &str, host: Option<&str>, now: i64) {
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let set = after(line, "set-cookie:");
        let header = after(line, "cookie:");
        if let Some(set) = set.or_else(|| {
            header
                .is_none()
                .then_some(line)
                .filter(|l| has_attributes(l))
        }) {
            set_cookie(out, set, number + 1, host, now);
            continue;
        }
        for pair in pairs(header.unwrap_or(line)) {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            match pair.split_once('=') {
                Some((name, value)) => {
                    let found = Found {
                        name: name.trim().to_owned(),
                        value: value.trim().to_owned(),
                        ..Found::default()
                    };
                    out.take(found, host, now);
                }
                None => out.problem(format!(
                    "Line {}: a part without = was left out.",
                    number + 1
                )),
            }
        }
    }
}

fn set_cookie(out: &mut Pasted, header: &str, line: usize, host: Option<&str>, now: i64) {
    let named = header.split(';').next().unwrap_or("").contains('=');
    // a Domain of its own stands in for the host
    let domain = pairs(header).iter().skip(1).find_map(|part| {
        let (name, value) = part.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("domain")
            .then(|| value.trim().trim_start_matches('.').to_ascii_lowercase())
    });
    let Some(host) = host.map(str::to_owned).or(domain) else {
        return out.problem(NO_HOST.to_owned());
    };
    let target = Target {
        host,
        path: "/".to_owned(),
        secure: true,
    };
    match parse_for(target, header, now) {
        Some(cookie) if named && !cookie.is_expired(now) => {
            out.cookies.retain(|old| {
                !(old.name == cookie.name && old.domain == cookie.domain && old.path == cookie.path)
            });
            out.cookies.push(cookie);
        }
        _ => out.problem(format!("Line {line}: this Set-Cookie would be refused.")),
    }
}

/// Name, Value, Domain, Path, Expires, Size, HttpOnly, Secure, SameSite, tab separated.
fn table(out: &mut Pasted, text: &str, host: Option<&str>, now: i64) {
    for (number, line) in text.lines().enumerate() {
        let cells: Vec<&str> = line.split('\t').collect();
        let cell = |at: usize| cells.get(at).map_or("", |c| c.trim());
        if line.trim().is_empty() || cell(0) == "Name" && cell(1) == "Value" {
            continue;
        }
        if cells.len() < 2 {
            out.problem(format!("Line {}: not a row of the table.", number + 1));
            continue;
        }
        let expires = match cell(4) {
            "" | "Session" => None,
            date => match date::iso(date).or_else(|| date::parse(date)) {
                Some(at) => Some(at),
                None => {
                    out.problem(format!("Line {}: the date was not understood.", number + 1));
                    None
                }
            },
        };
        let found = Found {
            name: cell(0).to_owned(),
            value: cell(1).to_owned(),
            domain: cell(2).to_owned(),
            path: cell(3).to_owned(),
            expires,
            http_only: !cell(6).is_empty(),
            secure: !cell(7).is_empty(),
            same_site: same_site(cell(8)),
            host_only: None,
        };
        out.take(found, host, now);
    }
}

fn same_site(text: &str) -> SameSite {
    match text.to_ascii_lowercase().as_str() {
        "none" | "no_restriction" => SameSite::None,
        "lax" => SameSite::Lax,
        "strict" => SameSite::Strict,
        _ => SameSite::Default,
    }
}

/// A list of cookie objects, or an object with a `cookies` list.
fn json(out: &mut Pasted, text: &str, host: Option<&str>, now: i64) {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return out.problem("This JSON can't be read.".to_owned());
    };
    let list = value.get("cookies").unwrap_or(&value);
    let Some(list) = list.as_array() else {
        return out.problem("This JSON holds no list of cookies.".to_owned());
    };
    for (number, item) in list.iter().enumerate() {
        let text = |key: &str| item.get(key).and_then(Value::as_str);
        let flag = |key: &str| item.get(key).and_then(Value::as_bool);
        let (Some(name), Some(value)) = (text("name"), text("value")) else {
            out.problem(format!("Entry {}: no name or value.", number + 1));
            continue;
        };
        let expires = ["expirationDate", "expires", "expiry"]
            .iter()
            .find_map(|key| item.get(*key))
            .and_then(|at| match at {
                // -1 and 0 are a session cookie
                Value::Number(at) => at.as_f64().filter(|at| *at > 0.0).map(|at| at as i64),
                Value::String(at) => date::iso(at).or_else(|| date::parse(at)),
                _ => None,
            });
        let found = Found {
            name: name.to_owned(),
            value: value.to_owned(),
            domain: text("domain").unwrap_or("").to_owned(),
            path: text("path").unwrap_or("").to_owned(),
            expires: expires.filter(|_| flag("session") != Some(true)),
            secure: flag("secure").unwrap_or(false),
            http_only: flag("httpOnly").unwrap_or(false),
            host_only: flag("hostOnly"),
            same_site: same_site(text("sameSite").unwrap_or("")),
        };
        out.take(found, host, now);
    }
}

#[cfg(test)]
mod tests;
