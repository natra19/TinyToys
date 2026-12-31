//! The fields of the auth types that do not fit `User name` and `Password`: OAuth 2, Digest and
//! AWS. One list, so that the request and the settings of a level show the same.

use tt_http::model::{Auth, ClientAuthentication, OAuth2, OAuthGrant, SecretValue};

pub(crate) enum Value<'a> {
    Text(String),
    Secret(&'a SecretValue),
    Choice(&'static [&'static str], usize),
}

pub(crate) struct Field<'a> {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) placeholder: &'static str,
    pub(crate) value: Value<'a>,
}

const GRANTS: &[&str] = &["Authorization code (PKCE)", "Client credentials"];
const CLIENT_AUTH: &[&str] = &["Basic header", "Body"];

fn field<'a>(id: &'static str, label: &'static str, value: Value<'a>) -> Field<'a> {
    Field {
        id,
        label,
        placeholder: "",
        value,
    }
}

fn text<'a>(id: &'static str, label: &'static str, value: &str) -> Field<'a> {
    field(id, label, Value::Text(value.to_owned()))
}

fn secret<'a>(id: &'static str, label: &'static str, value: &'a SecretValue) -> Field<'a> {
    field(id, label, Value::Secret(value))
}

fn oauth(oauth: &OAuth2) -> Vec<Field<'_>> {
    let code = oauth.grant == OAuthGrant::AuthorizationCode;
    let mut fields = vec![field(
        "grant",
        "Grant",
        Value::Choice(GRANTS, usize::from(!code)),
    )];
    if code {
        fields.push(text(
            "authorization-url",
            "Authorization URL",
            &oauth.authorization_url,
        ));
    }
    fields.extend([
        text("token-url", "Token URL", &oauth.token_url),
        text("client-id", "Client ID", &oauth.client_id),
        secret("client-secret", "Client secret", &oauth.client_secret),
        text("scope", "Scope", &oauth.scope),
        field(
            "client-authentication",
            "Client authentication",
            Value::Choice(
                CLIENT_AUTH,
                usize::from(oauth.client_authentication == ClientAuthentication::Body),
            ),
        ),
    ]);
    if code {
        let mut port = text(
            "redirect-port",
            "Redirect port",
            &oauth
                .redirect_port
                .map_or_else(String::new, |p| p.to_string()),
        );
        port.placeholder = "Any free port";
        fields.push(port);
    }
    fields
}

pub(crate) fn fields(auth: &Auth) -> Vec<Field<'_>> {
    match auth {
        Auth::OAuth2(settings) => oauth(settings),
        Auth::Digest {
            user_name,
            password,
        } => vec![
            text("user-name", "User name", user_name),
            secret("password", "Password", password),
        ],
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            let mut token = secret("session-token", "Session token", session_token);
            token.placeholder = "Optional";
            vec![
                secret("access-key", "Access key", access_key),
                secret("secret-key", "Secret key", secret_key),
                token,
                text("region", "Region", region),
                text("service", "Service", service),
            ]
        }
        _ => Vec::new(),
    }
}

fn secret_of<'a>(auth: &'a mut Auth, id: &str) -> Option<&'a mut SecretValue> {
    match (auth, id) {
        (Auth::OAuth2(oauth), "client-secret") => Some(&mut oauth.client_secret),
        (Auth::Digest { password, .. }, "password") => Some(password),
        (Auth::Aws { access_key, .. }, "access-key") => Some(access_key),
        (Auth::Aws { secret_key, .. }, "secret-key") => Some(secret_key),
        (Auth::Aws { session_token, .. }, "session-token") => Some(session_token),
        _ => None,
    }
}

/// Sets a text or secret field; `true` if it is a secret one.
pub(crate) fn set(auth: &mut Auth, id: &str, value: &str) -> bool {
    if let Some(secret) = secret_of(auth, id) {
        *secret = SecretValue::Template(value.to_owned());
        return true;
    }
    let target = match (auth, id) {
        (Auth::OAuth2(o), "authorization-url") => &mut o.authorization_url,
        (Auth::OAuth2(o), "token-url") => &mut o.token_url,
        (Auth::OAuth2(o), "client-id") => &mut o.client_id,
        (Auth::OAuth2(o), "scope") => &mut o.scope,
        (Auth::OAuth2(o), "redirect-port") => {
            // what is no port leaves the one there; only an empty field means any
            let port = value.trim().parse::<u16>().ok().filter(|p| *p > 0);
            if port.is_some() || value.trim().is_empty() {
                o.redirect_port = port;
            }
            return false;
        }
        (Auth::Digest { user_name, .. }, "user-name") => user_name,
        (Auth::Aws { region, .. }, "region") => region,
        (Auth::Aws { service, .. }, "service") => service,
        _ => return false,
    };
    value.clone_into(target);
    false
}

pub(crate) fn choose(auth: &mut Auth, id: &str, at: usize) {
    let Auth::OAuth2(oauth) = auth else { return };
    match id {
        "grant" => {
            oauth.grant = if at == 1 {
                OAuthGrant::ClientCredentials
            } else {
                OAuthGrant::AuthorizationCode
            };
        }
        "client-authentication" => {
            oauth.client_authentication = if at == 1 {
                ClientAuthentication::Body
            } else {
                ClientAuthentication::BasicHeader
            };
        }
        _ => {}
    }
}
