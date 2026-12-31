//! Keeping secret values out of a command.

use crate::assemble::DeferredAuth;
use crate::mask::{MASK, Marked, for_history};
use crate::model::{ApiKeyPlacement, Body, FieldValue, Request};
use crate::vars;

pub(super) const PLACEHOLDER: &str = "{{secret}}";
/// As typed into a request: resolves to [`PLACEHOLDER`] and never to a variable.
const TYPED: &str = "\\{{secret}}";

/// The request with its typed secrets replaced, by the rules of history.
pub(super) fn request(original: &Request, api_key: Option<(&str, ApiKeyPlacement)>) -> Request {
    let mut kept = for_history(original, api_key);
    let swap = |text: &mut String| {
        if text.contains(MASK) {
            *text = text.replace(MASK, TYPED);
        }
    };
    swap(&mut kept.url);
    kept.headers.iter_mut().for_each(|row| swap(&mut row.value));
    kept.params.iter_mut().for_each(|row| swap(&mut row.value));
    swap_auth(&mut kept, &swap);
    match &mut kept.body {
        Body::Form(fields) | Body::Multipart(fields) => {
            for field in fields {
                if let FieldValue::Text(value) = &mut field.value {
                    swap(value);
                }
            }
        }
        // History drops large texts; the command needs them.
        _ => kept.body = original.body.clone(),
    }
    kept
}

fn swap_auth(request: &mut Request, swap: &impl Fn(&mut String)) {
    use crate::model::{Auth, SecretValue};
    let secret = |value: &mut SecretValue| {
        if let SecretValue::Template(text) = value {
            swap(text);
        }
    };
    match &mut request.auth {
        Auth::Inherit | Auth::None | Auth::ClientCert => {}
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => secret(password),
        Auth::Bearer { token } => secret(token),
        Auth::ApiKey { value, .. } => secret(value),
        Auth::OAuth2(oauth) => secret(&mut oauth.client_secret),
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            ..
        } => {
            secret(access_key);
            secret(secret_key);
            secret(session_token);
        }
    }
}

/// A value that only names variables holds nothing secret; anything else is replaced.
pub(super) fn value(text: &str) -> String {
    if text.is_empty() || vars::only_references(text) {
        text.to_owned()
    } else {
        PLACEHOLDER.to_owned()
    }
}

/// The text with each secret part replaced, keeping names and the scheme of a credential.
pub(super) fn marked(text: &Marked) -> String {
    if !text.has_secret() {
        return text.expose().to_owned();
    }
    let parts: Vec<&str> = text.secret_parts().collect();
    let masked = text.masked();
    let plain: Vec<&str> = masked.split(MASK).collect();
    if plain.len() != parts.len() + 1 {
        return masked.replace(MASK, PLACEHOLDER);
    }
    let mut out = plain[0].to_owned();
    for (part, after) in parts.iter().zip(&plain[1..]) {
        let (scheme, rest) = match part.split_once(' ') {
            Some((scheme, rest))
                if ["bearer", "basic", "token"]
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known)) =>
            {
                (&part[..=scheme.len()], rest)
            }
            _ => ("", *part),
        };
        out.push_str(scheme);
        out.push_str(&value(&names(rest)));
        out.push_str(after);
    }
    out
}

/// A URL or form body carries `{{name}}` percent-encoded; shown as typed again.
pub(super) fn names(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("%7B%7B") {
        let inner = &rest[open + 6..];
        let end = inner
            .find(|c: char| !(c.is_ascii_alphanumeric() || "_.-$".contains(c)))
            .unwrap_or(inner.len());
        if end > 0 && inner[end..].starts_with("%7D%7D") {
            out.push_str(&rest[..open]);
            out.push_str("{{");
            out.push_str(&inner[..end]);
            out.push_str("}}");
            rest = &inner[end + 6..];
        } else {
            out.push_str(&rest[..open + 6]);
            rest = inner;
        }
    }
    out.push_str(rest);
    out
}

/// Whether the auth that is still to be computed carries a secret.
pub(super) fn is_secret_auth(auth: Option<&DeferredAuth>) -> bool {
    matches!(
        auth,
        Some(DeferredAuth::Digest { .. } | DeferredAuth::Aws { .. })
    )
}
