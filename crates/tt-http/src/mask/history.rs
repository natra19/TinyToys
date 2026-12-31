//! What history keeps of a request: the unresolved one, without typed secrets.

use super::{MASK, is_credential_header};
use crate::model::{ApiKeyPlacement, Auth, Body, BodyField, FieldValue, Request, Row, SecretValue};
use crate::vars;

const SENSITIVE_FIELDS: [&str; 11] = [
    "token",
    "access_token",
    "refresh_token",
    "key",
    "api_key",
    "apikey",
    "secret",
    "client_secret",
    "password",
    "sig",
    "signature",
];
/// Longer body texts are not stored.
const MAX_STORED_BODY: usize = 64 * 1024;

/// The copy of `request` that history stores. `api_key` is the name and placement of the API key
/// auth in effect, also when it is inherited.
pub fn for_history(request: &Request, api_key: Option<(&str, ApiKeyPlacement)>) -> Request {
    let mut kept = request.clone();
    let own = match &request.auth {
        Auth::ApiKey {
            name, placement, ..
        } => Some((name.as_str(), *placement)),
        _ => None,
    };
    let names: Vec<(&str, ApiKeyPlacement)> = own.into_iter().chain(api_key).collect();
    let key_in = |placement| {
        names
            .iter()
            .filter(move |(_, at)| *at == placement)
            .map(|(name, _)| *name)
    };
    let headers: Vec<&str> = key_in(ApiKeyPlacement::Header).collect();
    let fields: Vec<&str> = key_in(ApiKeyPlacement::Query).collect();

    for row in &mut kept.headers {
        let sensitive = is_credential_header(&row.name) || is_one_of(&row.name, &headers);
        if sensitive && !is_placeholder_header(&row.value) {
            row.value = MASK.to_owned();
        }
    }
    mask_rows(&mut kept.params, &fields);
    kept.url = mask_url(&request.url, &fields);
    mask_auth(&mut kept.auth);
    mask_body(&mut kept.body, &fields);
    kept
}

fn is_one_of(name: &str, list: &[&str]) -> bool {
    let name = name.trim();
    list.iter().any(|item| item.eq_ignore_ascii_case(name))
}

fn is_sensitive_field(name: &str, api_key: &[&str]) -> bool {
    let name = decode_name(name);
    is_one_of(&name, &SENSITIVE_FIELDS) || is_one_of(&name, api_key)
}

fn mask_value(value: &mut String) {
    if !value.is_empty() && !vars::only_references(value) {
        *value = MASK.to_owned();
    }
}

fn mask_rows(rows: &mut [Row], api_key: &[&str]) {
    for row in rows {
        if is_sensitive_field(&row.name, api_key) {
            mask_value(&mut row.value);
        }
    }
}

/// `{{token}}` or `Bearer {{token}}`: nothing secret is written there.
fn is_placeholder_header(value: &str) -> bool {
    let value = value.trim();
    let rest = match value.split_once(' ') {
        Some((scheme, rest))
            if ["bearer", "basic", "token"]
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known)) =>
        {
            rest
        }
        _ => value,
    };
    value.is_empty() || vars::only_references(rest)
}

fn mask_secret(secret: &mut SecretValue) {
    if let SecretValue::Template(text) = secret {
        mask_value(text);
    }
}

fn mask_auth(auth: &mut Auth) {
    match auth {
        Auth::Inherit | Auth::None | Auth::ClientCert => {}
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => mask_secret(password),
        Auth::Bearer { token } => mask_secret(token),
        Auth::ApiKey { value, .. } => mask_secret(value),
        Auth::OAuth2(oauth) => mask_secret(&mut oauth.client_secret),
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            ..
        } => {
            mask_secret(access_key);
            mask_secret(secret_key);
            mask_secret(session_token);
        }
    }
}

fn mask_body(body: &mut Body, api_key: &[&str]) {
    let drop_if_large = |text: &mut String| {
        if text.len() > MAX_STORED_BODY {
            text.clear();
        }
    };
    match body {
        Body::None | Body::File { .. } => {}
        Body::Json(body) | Body::Text(body) | Body::Xml(body) => drop_if_large(&mut body.text),
        Body::Graphql { query, variables } => {
            drop_if_large(query);
            drop_if_large(variables);
        }
        Body::Form(fields) | Body::Multipart(fields) => mask_fields(fields, api_key),
    }
}

fn mask_fields(fields: &mut [BodyField], api_key: &[&str]) {
    for field in fields {
        if let FieldValue::Text(value) = &mut field.value
            && is_sensitive_field(&field.name, api_key)
        {
            mask_value(value);
        }
    }
}

/// Masks a typed password and sensitive query values; the fragment is never sent and is dropped.
fn mask_url(url: &str, api_key: &[&str]) -> String {
    // Braces around anything that is not a variable are plain text, so `#` there is a fragment
    // as well; inside a variable there is none.
    // The user name and password first: they may hold `?` and `#`.
    let url = mask_user_info(url);
    let url = url.split('#').next().unwrap_or(&url);
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let mut out = base.to_owned();
    if let Some(query) = query {
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((name, value)) if is_sensitive_field(name, api_key) => {
                    let mut value = value.to_owned();
                    mask_value(&mut value);
                    format!("{name}={value}")
                }
                _ => pair.to_owned(),
            })
            .collect();
        out.push('?');
        out.push_str(&pairs.join("&"));
    }
    out
}

fn mask_user_info(url: &str) -> String {
    let start = url.find("://").map_or(0, |at| at + 3);
    let end = url[start..].find('/').map_or(url.len(), |at| start + at);
    let authority = &url[start..end];
    let Some(at) = authority.rfind('@') else {
        return url.to_owned();
    };
    // `host:8080?mail=a@b` is a query; `user:pa?ss@host` is a password.
    if let Some(cut) = authority.find(['?', '#'])
        && cut < at
        && is_host(&authority[..cut])
        && (authority[cut..].starts_with('#') || authority[cut..at].contains('='))
    {
        return url.to_owned();
    }
    format!("{}{MASK}{}", &url[..start], &url[start + at..])
}

fn is_host(text: &str) -> bool {
    !text.contains('@')
        && (text.ends_with(']')
            || text.rsplit_once(':').is_none_or(|(_, port)| {
                !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
            }))
}

/// `api%5Fkey` and `api_key` are the same name to a server.
fn decode_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|hex| bytes[at] == b'%' && hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
