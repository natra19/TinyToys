//! What both Bruno syntaxes say alike: auth and values taken from a response.

use super::super::report::{Report, word};
use crate::model::{
    ApiKeyPlacement, Auth, Capture, CaptureKeep, CaptureSource, ClientAuthentication, OAuth2,
    OAuthGrant, SecretValue,
};

/// `get` takes the key as `.bru` writes it.
pub(super) fn auth(
    kind: &str,
    get: &dyn Fn(&str) -> String,
    at: &str,
    report: &mut Report,
) -> Auth {
    let secret = |key: &str| SecretValue::Template(get(key));
    match kind {
        "" | "inherit" => Auth::Inherit,
        "none" => Auth::None,
        "basic" => Auth::Basic {
            user_name: get("username"),
            password: secret("password"),
        },
        "digest" => Auth::Digest {
            user_name: get("username"),
            password: secret("password"),
        },
        "bearer" => Auth::Bearer {
            token: secret("token"),
        },
        "apikey" => Auth::ApiKey {
            name: get("key"),
            value: secret("value"),
            placement: if get("placement").starts_with("query") {
                ApiKeyPlacement::Query
            } else {
                ApiKeyPlacement::Header
            },
        },
        "awsv4" => Auth::Aws {
            access_key: secret("accessKeyId"),
            secret_key: secret("secretAccessKey"),
            session_token: secret("sessionToken"),
            region: get("region"),
            service: get("service"),
        },
        "oauth2" => {
            let grant = match get("grant_type").as_str() {
                "client_credentials" => OAuthGrant::ClientCredentials,
                "" | "authorization_code" => OAuthGrant::AuthorizationCode,
                other => {
                    report.add(at, format!("OAuth 2 grant {}", word(other)));
                    return Auth::None;
                }
            };
            Auth::OAuth2(OAuth2 {
                grant,
                authorization_url: get("authorization_url"),
                token_url: get("access_token_url"),
                client_id: get("client_id"),
                client_secret: secret("client_secret"),
                scope: get("scope"),
                client_authentication: if get("credentials_placement") == "body" {
                    ClientAuthentication::Body
                } else {
                    ClientAuthentication::BasicHeader
                },
                redirect_port: None,
            })
        }
        other => {
            report.add(at, format!("{} authentication", word(other)));
            Auth::None
        }
    }
}

/// `.a`, `["a"]`, `['a']` and `[0]` steps after `res.body`, as a JSON path.
fn json_path(mut rest: &str) -> Option<String> {
    let mut path = "$".to_owned();
    let name = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    while !rest.is_empty() {
        let step;
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(|c| !name(c)).unwrap_or(after.len());
            (step, rest) = (&after[..end], &after[end..]);
            if step.is_empty() {
                return None;
            }
            path.push('.');
            path.push_str(step);
        } else {
            let (inner, after) = rest.strip_prefix('[')?.split_once(']')?;
            rest = after;
            if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                path.push_str(&format!("[{inner}]"));
            } else {
                let key = quoted(inner)?;
                path.push_str(&format!("[\"{key}\"]"));
            }
        }
    }
    Some(path)
}

fn quoted(text: &str) -> Option<&str> {
    let inner = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))?;
    (!inner.contains(['"', '\'', '\\'])).then_some(inner)
}

/// An extract rule `name: res.…`; `None` for any other expression.
pub(super) fn capture(variable: &str, expression: &str) -> Option<Capture> {
    let expression = expression.trim();
    let (from, path) = if expression == "res.status" {
        (CaptureSource::Status, String::new())
    } else if let Some(rest) = expression.strip_prefix("res.body") {
        (CaptureSource::Json, json_path(rest)?)
    } else {
        let rest = expression.strip_prefix("res.headers")?;
        let name = match rest.strip_prefix('.') {
            Some(name) => name,
            None => quoted(rest.strip_prefix('[')?.strip_suffix(']')?)?,
        };
        let token = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(token) {
            return None;
        }
        (CaptureSource::Header, name.to_owned())
    };
    let lower = variable.to_ascii_lowercase();
    Some(Capture {
        from,
        path,
        variable: variable.to_owned(),
        secret: ["token", "secret", "password"]
            .iter()
            .any(|word| lower.contains(word)),
        keep: CaptureKeep::UntilClosed,
    })
}
