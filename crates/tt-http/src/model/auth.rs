//! `[auth]`

/// A secret field of the Auth tab.
#[derive(Clone, PartialEq, Eq)]
pub enum SecretValue {
    /// Text of the file: a template with `{{`, or a literal from a hand-written file, which is
    /// sent as written and becomes [`SecretValue::Stored`] when saved from the Auth tab.
    Template(String),
    /// `{ secret = "<16 hex>" }`: the key of the value in the local secret store.
    Stored(String),
}

impl Default for SecretValue {
    fn default() -> Self {
        Self::Template(String::new())
    }
}

/// Never prints the text of the file, which may be a literal secret.
impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Template(_) => "Template(..)",
            Self::Stored(_) => "Stored(..)",
        })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Auth {
    #[default]
    Inherit,
    None,
    Basic {
        user_name: String,
        password: SecretValue,
    },
    Bearer {
        token: SecretValue,
    },
    ApiKey {
        name: String,
        value: SecretValue,
        placement: ApiKeyPlacement,
    },
    OAuth2(OAuth2),
    Digest {
        user_name: String,
        password: SecretValue,
    },
    Aws {
        access_key: SecretValue,
        secret_key: SecretValue,
        session_token: SecretValue,
        region: String,
        service: String,
    },
    /// The chosen certificate is stored on this PC, never in a file.
    ClientCert,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ApiKeyPlacement {
    #[default]
    Header,
    Query,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct OAuth2 {
    pub grant: OAuthGrant,
    pub authorization_url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: SecretValue,
    pub scope: String,
    pub client_authentication: ClientAuthentication,
    /// `None` means any free port.
    pub redirect_port: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OAuthGrant {
    #[default]
    AuthorizationCode,
    ClientCredentials,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClientAuthentication {
    #[default]
    BasicHeader,
    Body,
}

opaque_debug!(Auth, OAuth2);
