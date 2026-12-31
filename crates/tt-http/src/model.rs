//! What the files of a collection hold. Types only:
//! reading and writing them is [`crate::store`].

/// These hold what a user or a stranger typed, credentials included: `Debug` shows none of it.
macro_rules! opaque_debug {
    ($($type:ident),+) => {$(
        impl std::fmt::Debug for $type {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($type), "(..)"))
            }
        }
    )+};
}

mod auth;
mod body;

pub use auth::{ApiKeyPlacement, Auth, ClientAuthentication, OAuth2, OAuthGrant, SecretValue};
pub use body::{Body, BodyField, FieldValue, TextBody};

/// The newest file format this version writes; every file starts with `format = 1`.
pub const FORMAT: u32 = 1;

/// A header or query parameter row.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub value: String,
    pub enabled: bool,
}

/// A variable of a collection, folder or environment.
#[derive(Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: VariableValue,
}

#[derive(Clone, PartialEq, Eq)]
pub enum VariableValue {
    Plain(String),
    /// `secret = true`: the value is in the local secret store, never in the file.
    Secret,
}

/// `collection.toml`
#[derive(Clone, PartialEq, Eq)]
pub struct Collection {
    pub format: u32,
    /// Random UUID v4, written when the collection is made.
    pub id: String,
    pub name: String,
    /// Child file and folder names.
    pub order: Vec<String>,
    pub auth: Auth,
    pub headers: Vec<Row>,
    pub variables: Vec<Variable>,
}

/// `folder.toml`
#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    pub format: u32,
    pub name: String,
    pub order: Vec<String>,
    pub auth: Auth,
    pub headers: Vec<Row>,
    pub variables: Vec<Variable>,
}

/// `environments/<env>.toml`
#[derive(Clone, PartialEq, Eq)]
pub struct Environment {
    pub format: u32,
    pub name: String,
    pub variables: Vec<Variable>,
}

/// `<request>.toml`. It has no id: its path is its identity.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub format: u32,
    pub name: String,
    pub method: String,
    /// Holds the checked query parameters.
    pub url: String,
    pub description: String,
    /// Names of inherited and automatic headers that are unchecked.
    pub skip_headers: Vec<String>,
    /// Unchecked query parameters only.
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub auth: Auth,
    pub body: Body,
    pub settings: RequestSettings,
    pub captures: Vec<Capture>,
}

/// `[settings]` of a request; `None` means the default from the settings of the tool.
/// Certificate checking, proxy and client certificate are never in a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestSettings {
    pub timeout_ms: Option<u32>,
    pub follow_redirects: Option<bool>,
    pub http_version: HttpVersion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpVersion {
    #[default]
    Automatic,
    Http11,
}

/// One row of `[[captures]]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub from: CaptureSource,
    /// Header or cookie name, or JSON path; empty for the status.
    pub path: String,
    pub variable: String,
    pub secret: bool,
    pub keep: CaptureKeep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureSource {
    Status,
    Header,
    Cookie,
    Json,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptureKeep {
    #[default]
    UntilClosed,
    OnThisPc,
}

opaque_debug!(
    Row,
    Variable,
    VariableValue,
    Collection,
    Folder,
    Environment,
    Request
);
