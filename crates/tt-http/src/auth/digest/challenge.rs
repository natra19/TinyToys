//! Reading `WWW-Authenticate` (RFC 9110 §11): several challenges, in one header or many.

use super::DigestError;

/// Longer header values are not read, and no further challenges after this many.
const MAX_VALUE: usize = 32 * 1024;
const MAX_CHALLENGES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Md5,
    Sha256,
}

/// A Digest challenge that can be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub algorithm: Algorithm,
    /// The `-sess` form.
    pub session: bool,
    pub stale: bool,
    pub userhash: bool,
    /// `charset=UTF-8`.
    pub utf8: bool,
}

impl Challenge {
    pub(super) fn algorithm_name(&self) -> &'static str {
        match (self.algorithm, self.session) {
            (Algorithm::Md5, false) => "MD5",
            (Algorithm::Md5, true) => "MD5-sess",
            (Algorithm::Sha256, false) => "SHA-256",
            (Algorithm::Sha256, true) => "SHA-256-sess",
        }
    }
}

/// The first Digest challenge that can be answered, as the server ordered them (RFC 7616 §3.7).
/// `None` when there is no Digest challenge.
pub fn choose(values: &[&str]) -> Result<Option<Challenge>, DigestError> {
    let mut digest = false;
    for value in values {
        for (scheme, params) in challenges(value) {
            if !scheme.eq_ignore_ascii_case("Digest") {
                continue;
            }
            digest = true;
            if let Some(challenge) = supported(&params) {
                return Ok(Some(challenge));
            }
        }
    }
    if digest {
        Err(DigestError::Unsupported)
    } else {
        Ok(None)
    }
}

fn supported(params: &[(String, String)]) -> Option<Challenge> {
    let get = |name: &str| {
        params
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let is = |name: &str, wanted: &str| get(name).is_some_and(|v| v.eq_ignore_ascii_case(wanted));
    let name = get("algorithm").unwrap_or("MD5").to_ascii_uppercase();
    let (base, session) = match name.strip_suffix("-SESS") {
        Some(base) => (base, true),
        None => (name.as_str(), false),
    };
    let algorithm = match base {
        "MD5" => Algorithm::Md5,
        "SHA-256" => Algorithm::Sha256,
        _ => return None,
    };
    // Without `qop` it would be the weaker scheme of RFC 2069, which is not offered.
    let auth = get("qop")?
        .split(',')
        .any(|qop| qop.trim().eq_ignore_ascii_case("auth"));
    let clean = |value: &str| !value.chars().any(char::is_control);
    let realm = get("realm").filter(|v| clean(v))?;
    let nonce = get("nonce").filter(|v| !v.is_empty() && clean(v))?;
    let opaque = get("opaque");
    if !auth || opaque.is_some_and(|v| !clean(v)) {
        return None;
    }
    Some(Challenge {
        realm: realm.to_owned(),
        nonce: nonce.to_owned(),
        opaque: opaque.map(str::to_owned),
        algorithm,
        session,
        stale: is("stale", "true"),
        userhash: is("userhash", "true"),
        utf8: is("charset", "UTF-8"),
    })
}

type Parsed = (String, Vec<(String, String)>);

/// Splits a header value into challenges. What cannot be read ends the reading; a challenge
/// with a broken or repeated parameter is left out.
fn challenges(value: &str) -> Vec<Parsed> {
    let mut found = Vec::new();
    if value.len() > MAX_VALUE {
        return found;
    }
    let mut rest = value;
    while found.len() < MAX_CHALLENGES {
        rest = rest.trim_start_matches([' ', '\t', ',']);
        let (scheme, after) = token(rest);
        if scheme.is_empty() {
            break;
        }
        let mut params: Vec<(String, String)> = Vec::new();
        let mut broken = false;
        rest = after.trim_start_matches([' ', '\t']);
        loop {
            let start = rest.trim_start_matches([' ', '\t', ',']);
            let (name, after) = token(start);
            let after = after.trim_start_matches([' ', '\t']);
            let Some(after) = after.strip_prefix('=').filter(|_| !name.is_empty()) else {
                // The next scheme, or the token68 of another scheme such as `Negotiate`.
                rest = start;
                break;
            };
            let after = after.trim_start_matches([' ', '\t']);
            let Some((text, after)) = parameter(after) else {
                broken = true;
                rest = "";
                break;
            };
            broken |= params.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
            params.push((name.to_owned(), text));
            rest = after;
        }
        if !broken {
            found.push((scheme.to_owned(), params));
        }
        // A token68 has characters no token has; they are skipped up to the next comma.
        if params_missing_and_stuck(rest) {
            rest = rest.find(',').map_or("", |at| &rest[at..]);
        }
    }
    found
}

/// Whether the text does not begin with something a scheme or parameter could begin with.
fn params_missing_and_stuck(rest: &str) -> bool {
    let rest = rest.trim_start_matches([' ', '\t', ',']);
    !rest.is_empty() && {
        let (name, after) = token(rest);
        name.is_empty() || !(after.is_empty() || after.starts_with([' ', '\t', ',']))
    }
}

fn token(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)))
        .unwrap_or(text.len());
    text.split_at(end)
}

/// A token or a quoted string with its escapes taken out.
fn parameter(text: &str) -> Option<(String, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.find([',', ' ', '\t']).unwrap_or(text.len());
        return Some((text[..end].to_owned(), &text[end..]));
    };
    let mut out = String::new();
    let mut chars = quoted.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((out, &quoted[at + 1..])),
            '\\' => out.push(chars.next()?.1),
            _ => out.push(c),
        }
    }
    None
}
