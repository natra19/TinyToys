//! What is handed to Windows.

use super::auth::DeferredAuth;
use super::url::Url;
use super::{AssembleError, headers};
use crate::mask::{Marked, Secrets};
use crate::vars::SecretUse;

const MIN_COOKIE_SECRET: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderSource {
    Request,
    /// The name of the collection or folder that sets it.
    Inherited(String),
    /// Made from Auth.
    Auth,
    /// Added by [`Wire::add_auth_header`] for one exchange; a redirect removes it.
    Signed,
    /// `Cookie` of the jar and the other automatic headers.
    Auto,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub name: Marked,
    pub value: Marked,
    pub source: HeaderSource,
    /// Holds a [`crate::vars::Value::Tracked`]: it stays behind on another origin.
    pub(crate) tracked: bool,
}

impl Header {
    /// Whether a variable whose value is followed went into it.
    pub fn is_tracked(&self) -> bool {
        self.tracked
    }

    /// Refuses CR, LF and NUL and a name that is not a token. The whole value of a header that
    /// carries credentials is secret.
    pub(crate) fn new(
        name: impl Into<String>,
        value: Marked,
        source: HeaderSource,
    ) -> Result<Self, AssembleError> {
        Self::marked(Marked::plain(name), value, source)
    }

    pub(crate) fn marked(
        name: Marked,
        mut value: Marked,
        source: HeaderSource,
    ) -> Result<Self, AssembleError> {
        if !headers::is_token(name.expose()) {
            return Err(AssembleError::HeaderName(name.masked()));
        }
        if has_line_break(value.expose()) {
            return Err(AssembleError::HeaderLineBreak(name.masked()));
        }
        if headers::is_credential(name.expose()) {
            value.mark_all();
        }
        Ok(Self {
            name,
            value,
            source,
            tracked: false,
        })
    }

    pub fn is(&self, name: &str) -> bool {
        self.name.expose().eq_ignore_ascii_case(name)
    }
}

pub(crate) fn has_line_break(text: &str) -> bool {
    text.contains(['\r', '\n', '\0'])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartValue {
    Text(Marked),
    /// The path as written; relative ones are relative to the collection folder.
    File(Marked),
}

/// One part of a multipart body; [`crate::multipart`] encodes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: Marked,
    pub value: PartValue,
    pub content_type: Option<Marked>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireBody {
    None,
    /// JSON, text, XML, form and GraphQL: the UTF-8 bytes to send.
    Text(Marked),
    Multipart(Vec<Part>),
    /// The path as written; relative ones are relative to the collection folder.
    File {
        path: Marked,
    },
}

impl WireBody {
    pub(crate) fn has_secret(&self) -> bool {
        match self {
            Self::None | Self::File { .. } => false,
            Self::Text(text) => text.has_secret(),
            Self::Multipart(parts) => parts.iter().any(|part| {
                part.name.has_secret()
                    || part.content_type.as_ref().is_some_and(Marked::has_secret)
                    || matches!(&part.value, PartValue::Text(text) if text.has_secret())
            }),
        }
    }
}

/// A request as it goes on the wire. `Debug` hides secrets.
#[derive(Clone, Debug)]
pub struct Wire {
    pub method: String,
    pub url: Url,
    /// In the order to hand to Windows, duplicates kept.
    pub headers: Vec<Header>,
    pub body: WireBody,
    /// What the auth still needs after assembly.
    pub deferred: Option<DeferredAuth>,
    /// The header of an API key auth, typed or made; it does not follow to another origin.
    pub api_key_header: Option<Marked>,
    /// The multipart boundary of this Send; see [`crate::multipart::boundary_of`].
    pub boundary: String,
    /// Whether the cookie jar is asked.
    pub(crate) jar: bool,
    /// Variables with no value: ask before sending.
    pub missing: Vec<String>,
    /// For the trust question.
    pub used_secrets: Vec<SecretUse>,
    /// For scrubbing what comes back: `Location`, the redirect chain, messages.
    pub secrets: Secrets,
    /// The tracked values it was made with, and whether the body holds one.
    pub(crate) tracked: Secrets,
    pub(crate) body_tracked: bool,
}

impl Wire {
    /// Whether a variable whose value is followed, a captured one, went into the body.
    pub fn body_is_tracked(&self) -> bool {
        self.body_tracked
    }

    pub fn has_header(&self, name: &str) -> bool {
        self.headers.iter().any(|header| header.is(name))
    }

    /// Adds the header of an auth that is computed after assembly (OAuth 2, Digest, AWS), in the
    /// place of auth. A typed header of that name wins. A redirect removes it again.
    pub fn add_auth_header(&mut self, name: &str, value: Marked) -> Result<(), AssembleError> {
        if self.has_header(name) {
            return Ok(());
        }
        let header = Header::new(name, value, HeaderSource::Signed)?;
        let at = self
            .headers
            .iter()
            .position(|header| header.source == HeaderSource::Auto)
            .unwrap_or(self.headers.len());
        register(&mut self.secrets, &header);
        self.headers.insert(at, header);
        Ok(())
    }

    pub(crate) fn add_cookie(&mut self, cookies: &dyn Fn(&Url) -> Option<String>) {
        if !self.jar || self.has_header("Cookie") {
            return;
        }
        let Some(value) = cookies(&self.url).filter(|value| !value.is_empty()) else {
            return;
        };
        // A cookie comes from a server: one that would split the header is left out.
        if let Ok(header) = Header::new("Cookie", Marked::plain(value), HeaderSource::Auto) {
            register(&mut self.secrets, &header);
            let at = self
                .headers
                .iter()
                .position(|header| header.source == HeaderSource::Auto)
                .unwrap_or(self.headers.len());
            self.headers.insert(at, header);
        }
    }

    /// Makes every secret part of the headers and the URL known to [`Wire::secrets`].
    pub(crate) fn register_secrets(&mut self) {
        for header in &self.headers {
            register(&mut self.secrets, header);
        }
        // Encoded by their place in the URL, which may differ from the usual forms.
        for part in self.url.full().secret_parts() {
            self.secrets.add(part);
        }
    }
}

/// The secret parts of a header, and of a credential also the value without its scheme.
fn register(secrets: &mut Secrets, header: &Header) {
    for part in header.value.secret_parts() {
        secrets.add(part);
        if let Some((_, token)) = part.split_once(' ')
            && headers::is_credential(header.name.expose())
        {
            secrets.add(token.trim());
        }
    }
    if header.name.expose().eq_ignore_ascii_case("cookie") {
        // A server may echo one cookie alone; short values would mask ordinary text.
        for (_, value) in header
            .value
            .expose()
            .split("; ")
            .filter_map(|pair| pair.split_once('='))
        {
            if value.len() >= MIN_COOKIE_SECRET {
                secrets.add(value);
            }
        }
    }
}
