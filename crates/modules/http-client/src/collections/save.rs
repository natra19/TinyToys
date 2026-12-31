//! Secrets on the way into a file: a literal in a secret field of Auth is kept on this PC and
//! the file gets a reference.

use tt_http::model::{Auth, Request, SecretValue};
use tt_http::store::local::{SecretName, Secrets, Source};
use tt_http::store::trust::CollectionKey;
use tt_http::vars::references;

use crate::adapters;

/// The secret fields of an `[auth]`.
pub(crate) fn secret_fields(auth: &mut Auth) -> Vec<&mut SecretValue> {
    match auth {
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => vec![password],
        Auth::Bearer { token } => vec![token],
        Auth::ApiKey { value, .. } => vec![value],
        Auth::OAuth2(oauth) => vec![&mut oauth.client_secret],
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            ..
        } => vec![access_key, secret_key, session_token],
        Auth::Inherit | Auth::None | Auth::ClientCert => Vec::new(),
    }
}

pub(crate) fn new_reference() -> String {
    adapters::random::<8>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Where the secrets of a request come from and go to.
pub(crate) struct Move<'a> {
    pub(crate) from: Option<&'a CollectionKey>,
    pub(crate) to: Option<&'a CollectionKey>,
    /// The literals were typed by the user on this PC, not read from a file.
    pub(crate) typed: bool,
}

fn reference_of(auth: Option<&Auth>, at: usize) -> Option<String> {
    let mut old = auth?.clone();
    match secret_fields(&mut old).into_iter().nth(at)? {
        SecretValue::Stored(reference) => Some(reference.clone()),
        SecretValue::Template(_) => None,
    }
}

/// Makes `request` fit to be written. `false`: a literal secret can't be kept, because the
/// collection has no id.
pub(crate) fn keep_secrets(
    request: &mut Request,
    before: Option<&Auth>,
    secrets: &mut Secrets,
    at: &Move<'_>,
) -> bool {
    // a value typed over the stored one stays that secret, so its hosts stay with it
    let before =
        before.filter(|old| std::mem::discriminant(*old) == std::mem::discriminant(&request.auth));
    for (index, field) in secret_fields(&mut request.auth).into_iter().enumerate() {
        match field {
            SecretValue::Template(text) if text.is_empty() || !references(text).is_empty() => {}
            SecretValue::Template(text) => {
                let Some(key) = at.to else { return false };
                let kept = reference_of(before, index).filter(|_| at.typed);
                let reference = kept.unwrap_or_else(new_reference);
                let source = if at.typed {
                    Source::Typed
                } else {
                    Source::Other
                };
                secrets.set(key, SecretName::Auth(reference.clone()), text, true, source);
                *field = SecretValue::Stored(reference);
            }
            // a copy into another collection takes the value, never the allowed hosts
            SecretValue::Stored(reference) => {
                let (Some(from), Some(to)) = (at.from, at.to) else {
                    continue;
                };
                if from == to {
                    continue;
                }
                let name = SecretName::Auth(reference.clone());
                if let Some(value) = secrets.value(from, &name).map(str::to_owned) {
                    secrets.set(to, name, &value, true, Source::Other);
                }
            }
        }
    }
    true
}
