//! Changes to the other parts of a request: method, header and form rows, body kind, auth.

use tt_http::model::{ApiKeyPlacement, Auth, Body, FieldValue, OAuth2, Request, Row, SecretValue};

use super::Draft;

pub(crate) const METHODS: [&str; 9] = [
    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE", "QUERY",
];
/// Above this a body text is shown read-only.
pub(crate) const MAX_EDITED: usize = 200 * 1024;

pub(crate) const TEXT_TYPES: [&str; 6] = [
    "text/plain",
    "text/csv",
    "text/html",
    "text/markdown",
    "application/javascript",
    "application/x-ndjson",
];

/// Accepts a method typed into the field: an RFC 9110 token other than CONNECT.
pub(crate) fn custom_method(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    let token = !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    if !token {
        Err("The method is not a valid token.")
    } else if text.eq_ignore_ascii_case("CONNECT") {
        Err("CONNECT is not supported.")
    } else {
        Ok(text.to_owned())
    }
}

/// Writes a cell of a header table; an index past the end adds a row.
pub(crate) fn header(request: &mut Request, index: usize, name: Option<&str>, value: Option<&str>) {
    if index >= request.headers.len() {
        request.headers.push(Row {
            name: String::new(),
            value: String::new(),
            enabled: true,
        });
    }
    if let Some(row) = request.headers.get_mut(index) {
        if let Some(name) = name {
            name.clone_into(&mut row.name);
        }
        if let Some(value) = value {
            value.clone_into(&mut row.value);
        }
    }
}

/// Unchecks or checks an inherited or automatic header by name.
pub(crate) fn skip_header(request: &mut Request, name: &str, skip: bool) {
    request
        .skip_headers
        .retain(|kept| !kept.eq_ignore_ascii_case(name));
    if skip {
        request.skip_headers.push(name.to_owned());
    }
}

pub(crate) fn auth_kind(auth: &Auth) -> Option<usize> {
    match auth {
        Auth::Inherit => Some(0),
        Auth::None => Some(1),
        Auth::Basic { .. } => Some(2),
        Auth::Bearer { .. } => Some(3),
        Auth::ApiKey { .. } => Some(4),
        Auth::OAuth2(_) => Some(5),
        Auth::Digest { .. } => Some(6),
        Auth::Aws { .. } => Some(7),
        Auth::ClientCert => Some(8),
    }
}

pub(crate) fn set_auth_kind(auth: &mut Auth, kind: usize) {
    *auth = match kind {
        1 => Auth::None,
        2 => Auth::Basic {
            user_name: String::new(),
            password: SecretValue::default(),
        },
        3 => Auth::Bearer {
            token: SecretValue::default(),
        },
        4 => Auth::ApiKey {
            name: "X-Api-Key".to_owned(),
            value: SecretValue::default(),
            placement: ApiKeyPlacement::Header,
        },
        5 => Auth::OAuth2(OAuth2::default()),
        6 => Auth::Digest {
            user_name: String::new(),
            password: SecretValue::default(),
        },
        7 => Auth::Aws {
            access_key: SecretValue::default(),
            secret_key: SecretValue::default(),
            session_token: SecretValue::default(),
            region: String::new(),
            service: String::new(),
        },
        8 => Auth::ClientCert,
        _ => Auth::Inherit,
    };
}

/// What the other auth kinds held, so that going down the list and back loses nothing.
#[derive(Clone, Default)]
pub(crate) struct AuthSpare(std::collections::HashMap<usize, Auth>);

impl AuthSpare {
    pub(crate) fn switch(&mut self, auth: &mut Auth, kind: usize) {
        if auth_kind(auth) == Some(kind) {
            return;
        }
        let held = self.0.remove(&kind);
        let left = std::mem::take(auth);
        if let Some(at) = auth_kind(&left) {
            self.0.insert(at, left);
        }
        match held {
            Some(held) => *auth = held,
            None => set_auth_kind(auth, kind),
        }
    }
}

/// The text of a secret field as typed here; a stored reference shows as empty.
pub(crate) fn secret_text(value: &SecretValue) -> &str {
    match value {
        SecretValue::Template(text) => text,
        SecretValue::Stored(_) => "",
    }
}

/// The key of the stored value behind the secret field.
pub(crate) fn stored_reference(auth: &Auth) -> Option<&str> {
    match auth {
        Auth::Basic {
            password: secret, ..
        }
        | Auth::Bearer { token: secret }
        | Auth::ApiKey { value: secret, .. } => match secret {
            SecretValue::Stored(reference) => Some(reference),
            SecretValue::Template(_) => None,
        },
        _ => None,
    }
}

/// The one secret an inherited auth asks a value for.
pub(crate) fn inherited_reference(auth: &Auth) -> Option<&str> {
    let secret = match auth {
        Auth::Digest { password, .. } => password,
        Auth::OAuth2(oauth) => &oauth.client_secret,
        _ => return stored_reference(auth),
    };
    match secret {
        SecretValue::Stored(reference) => Some(reference),
        SecretValue::Template(_) => None,
    }
}

/// The fields of the shown auth: name (user name or key name) and the secret.
pub(crate) fn auth_fields(auth: &Auth) -> (&str, &str) {
    match auth {
        Auth::Basic {
            user_name,
            password,
        } => (user_name, secret_text(password)),
        Auth::Bearer { token } => ("", secret_text(token)),
        Auth::ApiKey { name, value, .. } => (name, secret_text(value)),
        _ => ("", ""),
    }
}

pub(crate) fn set_auth_name(auth: &mut Auth, text: &str) {
    if let Auth::Basic {
        user_name: name, ..
    }
    | Auth::ApiKey { name, .. } = auth
    {
        text.clone_into(name);
    }
}

pub(crate) fn set_auth_secret(auth: &mut Auth, text: &str) {
    if let Auth::Basic {
        password: secret, ..
    }
    | Auth::Bearer { token: secret }
    | Auth::ApiKey { value: secret, .. } = auth
    {
        *secret = SecretValue::Template(text.to_owned());
    }
}

/// History keeps a mask in the place of a typed secret. An entry opened again has the field
/// empty instead, so that the mask is never sent.
pub(crate) fn clear_masked(draft: &mut Draft) {
    let mask = tt_http::mask::MASK;
    let clear = |text: &mut String| {
        if text.contains(mask) {
            *text = text.replace(mask, "");
        }
    };
    let request = &mut draft.request;
    clear(&mut request.url);
    request.headers.iter_mut().for_each(|r| clear(&mut r.value));
    request.params.iter_mut().for_each(|r| clear(&mut r.value));
    match &mut request.auth {
        Auth::Basic { password: s, .. }
        | Auth::Bearer { token: s }
        | Auth::ApiKey { value: s, .. }
        | Auth::Digest { password: s, .. }
            if secret_text(s).contains(mask) =>
        {
            *s = SecretValue::default();
        }
        _ => {}
    }
    match &mut request.body {
        Body::Json(t) | Body::Text(t) | Body::Xml(t) => clear(&mut t.text),
        Body::Form(fields) | Body::Multipart(fields) => {
            for field in fields {
                if let FieldValue::Text(text) = &mut field.value {
                    clear(text);
                }
            }
        }
        Body::Graphql { query, variables } => {
            clear(query);
            clear(variables);
        }
        _ => {}
    }
}
