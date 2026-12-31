//! `auth` of a Postman request, folder or collection.

use serde_json::Value;

use super::super::limits::{self, MAX_FIELD, MAX_ROWS};
use super::super::read::{self, scalar};
use super::super::report::{Report, word};
use crate::model::{ApiKeyPlacement, Auth, ClientAuthentication, OAuth2, OAuthGrant, SecretValue};

/// `auth.<type>` is an array of `{key, value}` (2.1) or an object (2.0). `None` if too long.
fn attribute<'a>(auth: &'a Value, kind: &str, key: &str) -> Option<&'a Value> {
    match auth.get(kind) {
        Some(Value::Array(entries)) => entries
            .iter()
            .take(MAX_ROWS)
            .find(|entry| read::text_at(entry, "key") == key)
            .and_then(|entry| entry.get("value")),
        Some(object) => object.get(key),
        None => None,
    }
}

pub(super) fn auth(value: Option<&Value>, at: &str, report: &mut Report) -> Auth {
    let Some(auth) = value.filter(|a| a.is_object()) else {
        return Auth::Inherit;
    };
    let kind = word(read::text_at(auth, "type"));
    // Every field is charged before it is copied; a longer one is left empty.
    let spent = std::cell::RefCell::new(&mut *report);
    let get = |key: &str| match attribute(auth, &kind, key) {
        Some(Value::String(text)) => {
            limits::take(text, MAX_FIELD, at, "auth field", &mut spent.borrow_mut())
        }
        Some(other) => scalar(other),
        None => String::new(),
    };
    let secret = |key: &str| SecretValue::Template(get(key));
    match kind.as_str() {
        "noauth" => Auth::None,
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
            placement: if get("in") == "query" {
                ApiKeyPlacement::Query
            } else {
                ApiKeyPlacement::Header
            },
        },
        "awsv4" => Auth::Aws {
            access_key: secret("accessKey"),
            secret_key: secret("secretKey"),
            session_token: secret("sessionToken"),
            region: get("region"),
            service: get("service"),
        },
        "oauth2" => oauth2(&get, at, &spent),
        other => {
            spent
                .borrow_mut()
                .add(at, format!("{} authentication", word(other)));
            Auth::None
        }
    }
}

fn oauth2(
    get: &dyn Fn(&str) -> String,
    at: &str,
    report: &std::cell::RefCell<&mut Report>,
) -> Auth {
    let grant = match get("grant_type").as_str() {
        "client_credentials" => OAuthGrant::ClientCredentials,
        "" | "authorization_code" | "authorization_code_with_pkce" => OAuthGrant::AuthorizationCode,
        other => {
            report
                .borrow_mut()
                .add(at, format!("OAuth 2 grant {}", word(other)));
            return Auth::None;
        }
    };
    if !get("accessToken").is_empty() {
        report
            .borrow_mut()
            .add(at, "a stored OAuth token: get a new one");
    }
    Auth::OAuth2(OAuth2 {
        grant,
        authorization_url: get("authUrl"),
        token_url: get("accessTokenUrl"),
        client_id: get("clientId"),
        client_secret: SecretValue::Template(get("clientSecret")),
        scope: get("scope"),
        client_authentication: if get("client_authentication") == "body" {
            ClientAuthentication::Body
        } else {
            ClientAuthentication::BasicHeader
        },
        redirect_port: redirect_port(&get("redirect_uri")),
    })
}

/// The port of a loopback redirect address.
fn redirect_port(address: &str) -> Option<u16> {
    let rest = address
        .strip_prefix("http://127.0.0.1:")
        .or_else(|| address.strip_prefix("http://localhost:"))?;
    rest.split('/').next()?.parse().ok()
}
