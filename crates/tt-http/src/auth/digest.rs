//! Digest authentication (RFC 7616) as a state machine: a challenge goes in, the value of the
//! `Authorization` header comes out. Supported: MD5, SHA-256, their `-sess` forms, `qop=auth`.

mod challenge;

use md5::Md5;
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;

use super::hex;
use crate::assemble::{AssembleError, DeferredAuth, HeaderSource, Wire};
use crate::mask::{Marked, percent};

pub use challenge::{Algorithm, Challenge, choose};

/// How often a `stale=true` answer is retried after the first answer to a request.
const MAX_STALE: u8 = 1;

#[derive(Debug)]
struct Answered {
    algorithm: Algorithm,
    realm: String,
    method: String,
    uri: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum DigestError {
    #[error("The server asks for a kind of Digest TinyToys can't do.")]
    Unsupported,
}

/// The user name and password; no `Debug` on purpose.
#[derive(Clone, Copy)]
pub struct Credentials<'a> {
    pub user_name: &'a str,
    pub password: &'a str,
}

/// One Send, its redirects included. Keeps what was answered, so that wrong credentials end
/// after one try per request.
#[derive(Debug, Default)]
pub struct Digest {
    answered: Option<Answered>,
    stale: u8,
    nonce: String,
    count: u32,
}

impl Digest {
    pub fn new() -> Self {
        Self::default()
    }

    /// The answer to a 401. `challenges` are the values of its `WWW-Authenticate` headers,
    /// `uri` the request target as sent and `cnonce` fresh random text ([`cnonce`]).
    ///
    /// `Ok(None)` means the 401 is the result: no Digest challenge, or the credentials were
    /// already refused. Another method or `uri` (a redirect) is a new request. A challenge
    /// repeated for the same request is answered only when it says `stale` and keeps the realm
    /// and the algorithm.
    pub fn answer(
        &mut self,
        challenges: &[&str],
        method: &str,
        uri: &str,
        credentials: Credentials<'_>,
        cnonce: &str,
    ) -> Result<Option<String>, DigestError> {
        let Some(challenge) = choose(challenges)? else {
            return Ok(None);
        };
        let again = self
            .answered
            .as_ref()
            .filter(|last| last.method == method && last.uri == uri);
        if let Some(last) = again {
            let same = last.algorithm == challenge.algorithm && last.realm == challenge.realm;
            if !challenge.stale || !same || self.stale >= MAX_STALE {
                return Ok(None);
            }
            self.stale += 1;
        } else {
            self.stale = 0;
        }
        self.answered = Some(Answered {
            algorithm: challenge.algorithm,
            realm: challenge.realm.clone(),
            method: method.to_owned(),
            uri: uri.to_owned(),
        });
        if self.nonce != challenge.nonce {
            self.nonce.clone_from(&challenge.nonce);
            self.count = 0;
        }
        self.count += 1;
        let request = Request {
            method,
            uri,
            count: self.count,
            cnonce,
        };
        Ok(Some(header(&challenge, &request, credentials)))
    }

    /// [`Digest::answer`] for a wire whose deferred auth is Digest: the next request to send,
    /// or `None`.
    pub fn retry(
        &mut self,
        wire: &Wire,
        challenges: &[&str],
        cnonce: &str,
    ) -> Result<Option<Wire>, RetryError> {
        let Some(DeferredAuth::Digest {
            user_name,
            password,
        }) = &wire.deferred
        else {
            return Ok(None);
        };
        let credentials = Credentials {
            user_name: user_name.expose(),
            password: password.expose(),
        };
        let mut next = wire.clone();
        next.headers
            .retain(|header| header.source != HeaderSource::Signed);
        let target = next.url.target();
        let answer = self.answer(
            challenges,
            &next.method,
            target.expose(),
            credentials,
            cnonce,
        )?;
        let Some(value) = answer else {
            return Ok(None);
        };
        next.add_auth_header("Authorization", Marked::secret(value))?;
        Ok(Some(next))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RetryError {
    #[error(transparent)]
    Digest(#[from] DigestError),
    #[error(transparent)]
    Header(#[from] AssembleError),
}

/// A client nonce from random bytes.
pub fn cnonce(random: [u8; 16]) -> String {
    hex(&random)
}

struct Request<'a> {
    method: &'a str,
    uri: &'a str,
    count: u32,
    cnonce: &'a str,
}

fn header(challenge: &Challenge, request: &Request<'_>, credentials: Credentials<'_>) -> String {
    // RFC 7616 §4: with `charset=UTF-8` both are sent in Normalization Form C.
    let text = |value: &str| {
        if challenge.utf8 {
            value.nfc().collect::<String>()
        } else {
            value.to_owned()
        }
    };
    let user = text(credentials.user_name);
    let password = text(credentials.password);
    let algorithm = challenge.algorithm;
    let count = format!("{:08x}", request.count);
    let mut a1 = algorithm.hash(&format!("{user}:{}:{password}", challenge.realm));
    if challenge.session {
        a1 = algorithm.hash(&format!("{a1}:{}:{}", challenge.nonce, request.cnonce));
    }
    let a2 = algorithm.hash(&format!("{}:{}", request.method, request.uri));
    let response = algorithm.hash(&format!(
        "{a1}:{}:{count}:{}:auth:{a2}",
        challenge.nonce, request.cnonce
    ));
    let mut fields = vec![
        user_field(challenge, &user),
        format!("realm={}", quoted(&challenge.realm)),
        format!("uri={}", quoted(request.uri)),
        format!("algorithm={}", challenge.algorithm_name()),
        format!("nonce={}", quoted(&challenge.nonce)),
        format!("nc={count}"),
        format!("cnonce={}", quoted(request.cnonce)),
        "qop=auth".to_owned(),
        format!("response=\"{response}\""),
    ];
    if let Some(opaque) = &challenge.opaque {
        fields.push(format!("opaque={}", quoted(opaque)));
    }
    if challenge.userhash {
        fields.push("userhash=true".to_owned());
    }
    format!("Digest {}", fields.join(", "))
}

/// `username`, hashed if the server asks, or `username*` for what a quoted string cannot carry.
fn user_field(challenge: &Challenge, user: &str) -> String {
    if challenge.userhash {
        let hash = challenge
            .algorithm
            .hash(&format!("{user}:{}", challenge.realm));
        return format!("username=\"{hash}\"");
    }
    if user.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        return format!("username={}", quoted(user));
    }
    // RFC 8187 `attr-char` stays; everything else is percent-encoded.
    let encoded = percent(user, |b| {
        !(b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b))
    });
    format!("username*=UTF-8''{encoded}")
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

impl Algorithm {
    fn hash(self, text: &str) -> String {
        match self {
            Self::Md5 => hex(&Md5::digest(text.as_bytes())),
            Self::Sha256 => hex(&Sha256::digest(text.as_bytes())),
        }
    }
}

#[cfg(test)]
mod tests;
