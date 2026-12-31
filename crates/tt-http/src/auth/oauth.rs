//! OAuth 2: authorization code with PKCE (RFC 6749, 7636, 8252), client credentials and token
//! refresh. Nothing is sent here: [`Client`] builds the authorization URL and the token
//! requests as [`Wire`]s, and reads the answers.
//!
//! What the caller owes: run the trust question for every entry of a wire's `used_secrets`
//! (and for a stored refresh token) against the origin of that wire before it goes out, and
//! **never follow a redirect of a token request**, which would take the client secret along.
//! For a token request, a secret that was never sent is asked about, not bound silently.
//!
//! The access token is one of those entries: [`authorize`] records `SecretUse::Auth` with the
//! field [`TOKEN_FIELD`] on the API request, whose secret is `SecretName::Token(key)`. Ask on
//! every hop, after `authorize`, against that hop's origin.

mod token;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::hex;
use crate::assemble::{AssembleError, Header, HeaderSource, Input, Wire, WireBody, assemble};
use crate::mask::{Marked, form_encode};
use crate::model::{
    Auth, Body, ClientAuthentication, OAuth2, OAuthGrant, Request, RequestSettings, SecretValue,
};
use crate::vars::{Resolver, SecretUse};

pub(crate) use token::shown_error;
pub use token::{Next, TOKEN_FIELD, TokenError, TokenStatus, Tokens, authorize};

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum OAuthError {
    #[error(transparent)]
    Request(#[from] AssembleError),
    #[error("Fill in the {0}.")]
    Missing(&'static str),
}

/// One sign-in in the browser. No `Debug`: the verifier is a secret.
pub struct Flow {
    pub state: String,
    verifier: String,
    /// [`crate::auth::loopback::Listener::redirect_uri`].
    pub redirect_uri: String,
}

impl Flow {
    /// `random` is fresh from the system for every sign-in.
    pub fn new(random: [u8; 48], redirect_uri: String) -> Self {
        let (verifier, state) = random.split_at(32);
        Self {
            state: URL_SAFE_NO_PAD.encode(state),
            verifier: URL_SAFE_NO_PAD.encode(verifier),
            redirect_uri,
        }
    }

    /// The S256 code challenge.
    fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// The OAuth 2 settings of one request with their variables filled in. No `Debug`.
pub struct Client {
    pub grant: OAuthGrant,
    pub redirect_port: Option<u16>,
    client_authentication: ClientAuthentication,
    client_id: Marked,
    client_secret: Marked,
    scope: Marked,
    /// `None` for client credentials.
    authorization: Option<Wire>,
    /// The token request without body and client authentication.
    token: Wire,
}

impl Client {
    /// Resolves `oauth` with what `input` knows; `input.request` itself is not used.
    pub fn new(oauth: &OAuth2, input: &Input<'_>) -> Result<Self, OAuthError> {
        let mut resolver = Resolver::new(input.variables, input.dynamic);
        let resolve = |resolver: &mut Resolver, text: &str| {
            resolver.resolve(text).map_err(AssembleError::from)
        };
        let client_id = resolve(&mut resolver, &oauth.client_id)?;
        let scope = resolve(&mut resolver, &oauth.scope)?;
        // Of the client ID and scope, which also travel in the authorization URL.
        let visible = resolver.used_secrets().to_vec();
        let unfilled = resolver.missing().to_vec();
        let mut used = Vec::new();
        let mut client_secret = match &oauth.client_secret {
            SecretValue::Template(template) => resolve(&mut resolver, template)?,
            SecretValue::Stored(key) => {
                let field = "client secret";
                let stored =
                    (input.stored_secret)(key).ok_or(AssembleError::NoStoredSecret(field))?;
                used.push(SecretUse::Auth {
                    field,
                    key: key.clone(),
                });
                Marked::plain(stored)
            }
        };
        client_secret.mark_all();
        if client_id.is_empty() {
            return Err(OAuthError::Missing("client ID"));
        }
        used.extend_from_slice(resolver.used_secrets());

        let mut authorization = match oauth.grant {
            OAuthGrant::ClientCredentials => None,
            OAuthGrant::AuthorizationCode => {
                let url = &oauth.authorization_url;
                Some(skeleton(input, "GET", url, "authorization URL")?)
            }
        };
        let mut token = skeleton(input, "POST", &oauth.token_url, "token URL")?;
        token.used_secrets.extend(used);
        token.missing.extend_from_slice(resolver.missing());
        let values = [&client_id, &scope, &client_secret];
        for part in values.iter().flat_map(|value| value.secret_parts()) {
            token.secrets.add(part);
        }
        if let Some(wire) = &mut authorization {
            wire.used_secrets.extend(visible);
            wire.missing.extend(unfilled);
            for part in [&client_id, &scope]
                .into_iter()
                .flat_map(Marked::secret_parts)
            {
                wire.secrets.add(part);
            }
        }
        Ok(Self {
            grant: oauth.grant,
            redirect_port: oauth.redirect_port,
            client_authentication: oauth.client_authentication,
            client_id,
            client_secret,
            scope,
            authorization,
            token,
        })
    }

    /// The page to open in the browser: `url.full().expose()` of the wire. It is never sent by
    /// TinyToys; its `used_secrets` go through the trust question all the same. `None` for
    /// client credentials.
    pub fn authorization(&self, flow: &Flow) -> Option<Wire> {
        let mut wire = self.authorization.clone()?;
        let challenge = flow.challenge();
        let mut add = |name: &str, value: &Marked| {
            wire.url.append_query(&Marked::plain(name), value);
        };
        add("response_type", &Marked::plain("code"));
        add("client_id", &self.client_id);
        add("redirect_uri", &Marked::plain(&flow.redirect_uri));
        if !self.scope.is_empty() {
            add("scope", &self.scope);
        }
        add("state", &Marked::plain(&flow.state));
        add("code_challenge", &Marked::plain(challenge));
        add("code_challenge_method", &Marked::plain("S256"));
        Some(wire)
    }

    /// Exchanges the code of the redirect for tokens.
    pub fn code_request(&self, flow: &Flow, code: &str) -> Result<Wire, OAuthError> {
        self.token_request(&[
            ("grant_type", Marked::plain("authorization_code")),
            ("code", Marked::secret(code)),
            ("redirect_uri", Marked::plain(&flow.redirect_uri)),
            ("code_verifier", Marked::secret(&flow.verifier)),
        ])
    }

    pub fn client_credentials_request(&self) -> Result<Wire, OAuthError> {
        let mut fields = vec![("grant_type", Marked::plain("client_credentials"))];
        if !self.scope.is_empty() {
            fields.push(("scope", self.scope.clone()));
        }
        self.token_request(&fields)
    }

    /// No `scope`: the server then keeps what was granted (RFC 6749 §6).
    pub fn refresh_request(&self, refresh_token: &str) -> Result<Wire, OAuthError> {
        self.token_request(&[
            ("grant_type", Marked::plain("refresh_token")),
            ("refresh_token", Marked::secret(refresh_token)),
        ])
    }

    /// Names the stored tokens of these settings: a changed URL, client, scope or grant finds
    /// none, so an old refresh token never reaches another server.
    pub fn token_key(&self) -> String {
        let url = |wire: &Wire| wire.url.full().expose().to_owned();
        let parts = [
            match self.grant {
                OAuthGrant::AuthorizationCode => "code".to_owned(),
                OAuthGrant::ClientCredentials => "client".to_owned(),
            },
            self.authorization.as_ref().map(url).unwrap_or_default(),
            url(&self.token),
            self.client_id.expose().to_owned(),
            self.scope.expose().to_owned(),
        ];
        hex(&Sha256::digest(parts.join("\0").as_bytes())[..16])
    }

    /// The origin of the token endpoint, where secrets go.
    pub fn token_origin(&self) -> crate::assemble::Origin {
        self.token.url.origin()
    }

    fn token_request(&self, fields: &[(&str, Marked)]) -> Result<Wire, OAuthError> {
        let mut wire = self.token.clone();
        let secret = &self.client_secret;
        let basic =
            !secret.is_empty() && self.client_authentication == ClientAuthentication::BasicHeader;
        let mut fields = fields.to_vec();
        if basic {
            let pair = format!(
                "{}:{}",
                form_encode(self.client_id.expose()),
                form_encode(secret.expose())
            );
            let pair = STANDARD.encode(pair);
            wire.secrets.add(&pair);
            let value = Marked::secret(format!("Basic {pair}"));
            set_header(&mut wire, "Authorization", value)?;
        } else {
            fields.push(("client_id", self.client_id.clone()));
            if !secret.is_empty() {
                fields.push(("client_secret", secret.clone()));
            }
        }
        let mut body = Marked::default();
        for (name, value) in &fields {
            if !body.is_empty() {
                body.push_str("&");
            }
            body.push_str(name);
            body.push_str("=");
            body.push(&value.map(form_encode));
            for part in value.secret_parts() {
                wire.secrets.add(part);
            }
        }
        wire.body = WireBody::Text(body);
        let form = Marked::plain("application/x-www-form-urlencoded");
        set_header(&mut wire, "Content-Type", form)?;
        set_header(&mut wire, "Accept", Marked::plain("application/json"))?;
        Ok(wire)
    }
}

fn set_header(wire: &mut Wire, name: &str, value: Marked) -> Result<(), AssembleError> {
    let header = Header::marked(Marked::plain(name), value, HeaderSource::Auth)?;
    wire.headers.push(header);
    Ok(())
}

/// A request to one of the two endpoints, assembled like any other but without anything of the
/// collection, the folders or the cookie jar.
fn skeleton(
    input: &Input<'_>,
    method: &str,
    url: &str,
    what: &'static str,
) -> Result<Wire, OAuthError> {
    if url.trim().is_empty() {
        return Err(OAuthError::Missing(what));
    }
    let request = Request {
        format: crate::model::FORMAT,
        name: String::new(),
        method: method.to_owned(),
        url: url.to_owned(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::None,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    };
    Ok(assemble(&Input {
        request: &request,
        collection: None,
        folders: &[],
        variables: input.variables,
        dynamic: input.dynamic,
        stored_secret: input.stored_secret,
        cookies: &|_| None,
        user_agent: input.user_agent,
        boundary: input.boundary,
    })?)
}

#[cfg(test)]
mod tests;
