//! Which auth is in effect and what it adds.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::wire::{Header, HeaderSource};
use super::{AssembleError, Input, Url};
use crate::mask::Marked;
use crate::model::{ApiKeyPlacement, Auth, Collection, Folder, OAuth2, Request, SecretValue};
use crate::vars::{Resolver, SecretUse};

/// Auth that needs more than assembly: a token, a challenge, a signature or a certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeferredAuth {
    /// As written; [`crate::auth::oauth`] resolves it and finds the token.
    OAuth2(OAuth2),
    Digest {
        user_name: Marked,
        password: Marked,
    },
    Aws {
        access_key: Marked,
        secret_key: Marked,
        /// Empty when there is none.
        session_token: Marked,
        region: Marked,
        service: Marked,
    },
    /// The certificate is chosen on this PC.
    ClientCert,
}

/// The auth in effect: the request's, else that of the nearest folder that does not inherit,
/// else the collection's, else none. The second value names the level it comes from.
pub fn effective_auth<'a>(
    request: &'a Request,
    folders: &'a [&'a Folder],
    collection: Option<&'a Collection>,
) -> (&'a Auth, Option<&'a str>) {
    if request.auth != Auth::Inherit {
        return (&request.auth, None);
    }
    folders
        .iter()
        .rev()
        .map(|f| (&f.auth, Some(f.name.as_str())))
        .chain(collection.map(|c| (&c.auth, Some(c.name.as_str()))))
        .find(|(auth, _)| **auth != Auth::Inherit)
        .unwrap_or((&Auth::None, None))
}

#[derive(Default)]
pub(crate) struct Applied {
    pub header: Option<Header>,
    pub deferred: Option<DeferredAuth>,
    pub api_key_header: Option<Marked>,
}

struct Fields<'r, 'v, 'i> {
    resolver: &'r mut Resolver<'v>,
    input: &'r Input<'i>,
}

impl Fields<'_, '_, '_> {
    /// A secret field: all of it is hidden. A stored value is used as it is.
    fn secret(
        &mut self,
        value: &SecretValue,
        field: &'static str,
    ) -> Result<Marked, AssembleError> {
        let mut text = match value {
            SecretValue::Template(template) => self.resolver.resolve(template)?,
            SecretValue::Stored(key) => {
                let stored =
                    (self.input.stored_secret)(key).ok_or(AssembleError::NoStoredSecret(field))?;
                self.resolver.add_use(SecretUse::Auth {
                    field,
                    key: key.clone(),
                });
                Marked::plain(stored)
            }
        };
        text.mark_all();
        self.resolver.add_secret(text.expose());
        Ok(text)
    }
}

/// Adds what the auth in effect adds to the URL and returns its header. A typed header of the
/// same name wins, and then the secret is not even looked up.
pub(crate) fn apply(
    resolver: &mut Resolver,
    input: &Input,
    url: &mut Url,
    typed: &[Header],
) -> Result<Applied, AssembleError> {
    let (auth, _) = effective_auth(input.request, input.folders, input.collection);
    let mut applied = Applied::default();
    let mut fields = Fields { resolver, input };
    let header = |name: &str, value: Marked| Header::new(name, value, HeaderSource::Auth);
    let authorized = typed.iter().any(|header| header.is("Authorization"));

    match auth {
        Auth::Inherit | Auth::None => {}
        Auth::ClientCert => applied.deferred = Some(DeferredAuth::ClientCert),
        Auth::ApiKey {
            name,
            value,
            placement,
        } => api_key(
            &mut fields,
            &mut applied,
            url,
            typed,
            (name, value, *placement),
        )?,
        _ if authorized => {}
        Auth::Basic {
            user_name,
            password,
        } => applied.header = Some(basic(&mut fields, user_name, password)?),
        Auth::Bearer { token } => {
            let token = fields.secret(token, "token")?;
            if !token.is_empty() {
                let mut value = Marked::plain("Bearer ");
                value.push(&token);
                applied.header = Some(header("Authorization", value)?);
            }
        }
        Auth::OAuth2(oauth) => applied.deferred = Some(DeferredAuth::OAuth2(oauth.clone())),
        Auth::Digest {
            user_name,
            password,
        } => {
            applied.deferred = Some(DeferredAuth::Digest {
                user_name: fields.resolver.resolve(user_name)?,
                password: fields.secret(password, "password")?,
            });
        }
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            applied.deferred = Some(DeferredAuth::Aws {
                access_key: fields.secret(access_key, "access key")?,
                secret_key: fields.secret(secret_key, "secret key")?,
                session_token: fields.secret(session_token, "session token")?,
                region: fields.resolver.resolve(region)?,
                service: fields.resolver.resolve(service)?,
            });
        }
    }
    Ok(applied)
}

fn api_key(
    fields: &mut Fields,
    applied: &mut Applied,
    url: &mut Url,
    typed: &[Header],
    (name, value, placement): (&str, &SecretValue, ApiKeyPlacement),
) -> Result<(), AssembleError> {
    let name = fields.resolver.resolve(name)?;
    if name.is_empty() {
        return Ok(());
    }
    match placement {
        ApiKeyPlacement::Header => {
            applied.api_key_header = Some(name.clone());
            if !typed.iter().any(|header| header.is(name.expose())) {
                let value = fields.secret(value, "value")?;
                let mut made = Header::marked(name, value, HeaderSource::Auth)?;
                made.value.mark_all();
                applied.header = Some(made);
            }
        }
        ApiKeyPlacement::Query => {
            if !url.has_query(name.expose()) {
                let value = fields.secret(value, "value")?;
                url.append_query(&name, &value);
            }
        }
    }
    Ok(())
}

/// RFC 7617, with UTF-8.
fn basic(
    fields: &mut Fields,
    user_name: &str,
    password: &SecretValue,
) -> Result<Header, AssembleError> {
    let user = fields.resolver.resolve(user_name)?;
    let password = fields.secret(password, "password")?;
    // The first colon ends the user-id.
    if user.expose().contains(':') {
        return Err(AssembleError::UserNameColon);
    }
    let pair = format!("{}:{}", user.expose(), password.expose());
    let mut value = Marked::plain("Basic ");
    value.push_str(&STANDARD.encode(pair));
    Header::new("Authorization", value, HeaderSource::Auth)
}
