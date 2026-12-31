//! The token endpoint's answer, the tokens kept of it and when they are renewed.

use std::fmt;

use serde_json::{Value, json};
use thiserror::Error;

use crate::assemble::{AssembleError, Wire};
use crate::mask::{Marked, Secrets};
use crate::vars::SecretUse;

/// A token is renewed when it has this many seconds or fewer left.
const REFRESH_WITHIN: i64 = 30;
/// Longer answers are not read.
const MAX_ANSWER: usize = 64 * 1024;
const MAX_ERROR: usize = 80;
/// Lifetimes are cut here (ten years).
const MAX_LIFETIME: u64 = 315_360_000;

/// `Debug` shows nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    /// Unix seconds; `None` for no expiry.
    pub expires_at: Option<i64>,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tokens(..)")
    }
}

/// What a Send does with the tokens it finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Use,
    /// Ask for new ones first, as part of this Send.
    Refresh,
    /// `The token has expired. Get a new one.`
    Expired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenStatus {
    None,
    ExpiresIn { minutes: i64 },
    NoExpiry,
    Expired,
}

impl TokenStatus {
    pub fn of(tokens: Option<&Tokens>, now: i64) -> Self {
        match tokens.map(|tokens| tokens.expires_at) {
            None => Self::None,
            Some(None) => Self::NoExpiry,
            Some(Some(at)) if at <= now => Self::Expired,
            Some(Some(at)) => Self::ExpiresIn {
                minutes: (at - now).div_euclid(60),
            },
        }
    }
}

impl fmt::Display for TokenStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("No token."),
            Self::ExpiresIn { minutes } => write!(f, "Token expires in {minutes} min."),
            Self::NoExpiry => f.write_str("Token has no expiry."),
            Self::Expired => f.write_str("The token has expired. Get a new one."),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TokenError {
    #[error("The token request failed: {status} {error}.")]
    Refused { status: u16, error: String },
}

fn refused(status: u16, error: &str) -> TokenError {
    TokenError::Refused {
        status,
        error: error.to_owned(),
    }
}

/// The error code of a server as it may be shown: printable ASCII, short, and without any
/// secret it may echo.
pub(crate) fn shown_error(text: &str, secrets: &Secrets) -> String {
    // Whole secrets first, as one that is not ASCII would not survive the filter. Then again:
    // the filter joins one that junk had broken apart. Cut last, so no half secret stays.
    let printable: String = secrets
        .scrub(text)
        .chars()
        .filter(|c| (' '..='~').contains(c) || *c == '•')
        .collect();
    secrets.scrub(&printable).chars().take(MAX_ERROR).collect()
}

impl Tokens {
    /// Reads the answer to a token request. `secrets` are those of the request's wire;
    /// `previous` the refresh token it used, which stays if the server sends no new one.
    pub fn parse(
        status: u16,
        body: &[u8],
        now: i64,
        secrets: &Secrets,
        previous: Option<&str>,
    ) -> Result<Self, TokenError> {
        let answer: Value = Some(body)
            .filter(|body| body.len() <= MAX_ANSWER)
            .and_then(|body| serde_json::from_slice(body).ok())
            .unwrap_or_default();
        let text = |name: &str| answer.get(name).and_then(Value::as_str);
        if !(200..300).contains(&status) {
            let error = text("error").map(|e| shown_error(e, secrets));
            let error = error.filter(|e| !e.is_empty());
            return Err(refused(status, error.as_deref().unwrap_or("no error code")));
        }
        // RFC 6749 §7.1: a type that is not understood is not used. Some servers leave it out.
        let kind = text("token_type").unwrap_or("Bearer");
        if !kind.eq_ignore_ascii_case("Bearer") {
            return Err(refused(status, "unsupported token type"));
        }
        let usable =
            |token: &&str| !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic());
        let access_token = text("access_token")
            .filter(usable)
            .ok_or_else(|| refused(status, "no access token"))?;
        // Seconds as a number or a string, in any notation; a negative one has passed.
        let lifetime = answer
            .get("expires_in")
            .and_then(|value| {
                value
                    .as_f64()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
            .filter(|seconds: &f64| seconds.is_finite())
            .map(|seconds| seconds.clamp(0.0, MAX_LIFETIME as f64) as i64);
        Ok(Self {
            access_token: access_token.to_owned(),
            refresh_token: text("refresh_token")
                .filter(usable)
                .or(previous)
                .map(str::to_owned),
            expires_at: lifetime.map(|seconds| now.saturating_add(seconds)),
        })
    }

    pub fn refresh_token(&self) -> Option<&str> {
        self.refresh_token.as_deref()
    }

    pub fn next(&self, now: i64) -> Next {
        match self.expires_at {
            None => Next::Use,
            Some(at) if at.saturating_sub(now) > REFRESH_WITHIN => Next::Use,
            Some(_) if self.refresh_token.is_some() => Next::Refresh,
            Some(at) if at > now => Next::Use,
            Some(_) => Next::Expired,
        }
    }

    /// The access token and its expiry as one secret value. The refresh token is kept apart
    /// ([`Tokens::refresh_token`]): it is allowed to go to the token endpoint only.
    pub fn access_record(&self) -> String {
        json!({ "access_token": self.access_token, "expires_at": self.expires_at }).to_string()
    }

    /// The reverse of [`Tokens::access_record`].
    pub fn from_records(access: &str, refresh: Option<&str>) -> Option<Self> {
        let record: Value = serde_json::from_str(access).ok()?;
        Some(Self {
            access_token: record.get("access_token")?.as_str()?.to_owned(),
            refresh_token: refresh.map(str::to_owned),
            expires_at: record.get("expires_at").and_then(Value::as_i64),
        })
    }
}

/// The field name of the [`SecretUse`] that [`authorize`] leaves on a wire. Its key is the
/// [`super::Client::token_key`]: look the secret up as `SecretName::Token(key)`.
pub const TOKEN_FIELD: &str = "OAuth token";

/// Adds `Authorization: Bearer …` to the request, and the token to its `used_secrets` so that
/// the trust question is asked for this origin. A typed header wins and then nothing is used.
/// A redirect removes the header.
pub fn authorize(wire: &mut Wire, tokens: &Tokens, token_key: &str) -> Result<(), AssembleError> {
    if wire.has_header("Authorization") {
        return Ok(());
    }
    wire.secrets.add(&tokens.access_token);
    let value = Marked::secret(format!("Bearer {}", tokens.access_token));
    wire.add_auth_header("Authorization", value)?;
    let used = SecretUse::Auth {
        field: TOKEN_FIELD,
        key: token_key.to_owned(),
    };
    if !wire.used_secrets.contains(&used) {
        wire.used_secrets.push(used);
    }
    Ok(())
}
