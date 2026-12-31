//! From a request with filled-in variables to what is handed to Windows, and the refusals.

mod auth;
mod body;
mod headers;
mod url;
mod wire;

pub use auth::{DeferredAuth, effective_auth};
pub use headers::{InheritedRow, inherited_headers};
pub(crate) use headers::{is_credential, is_header_name};
pub use url::{Origin, Url};
pub use wire::{Header, HeaderSource, Part, PartValue, Wire, WireBody};

use thiserror::Error;

use crate::mask::Marked;
use crate::model::{Collection, Folder, Request};
use crate::vars::{Dynamic, Resolver, VarError, Variables};

/// The `User-Agent` of a request that types none and has not unchecked it: Chrome's on Windows, in
/// its reduced form, so that nothing a server sees names this app. Update the major version to
/// the current Chrome before every release.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
/// Sent unless typed or unchecked.
pub const ACCEPT_ENCODING: &str = "gzip, deflate, br, zstd";
/// For event streams: our zstd decoder holds output back, so events would show late.
const STREAM_ENCODING: &str = "gzip, deflate, br";

/// Why a request is not sent. No variant carries a secret.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AssembleError {
    #[error(transparent)]
    Variable(#[from] VarError),
    #[error("The method is not a valid token.")]
    Method,
    #[error("CONNECT is not supported.")]
    Connect,
    #[error("Only http and https addresses can be sent.")]
    Scheme,
    #[error("Put the user name and password on the Auth tab.")]
    UserInfo,
    #[error("This is not a valid http or https URL.")]
    InvalidUrl,
    #[error("A header value has a line break after variables are filled in: {0}.")]
    HeaderLineBreak(String),
    #[error("{0} is not a valid header name.")]
    HeaderName(String),
    #[error("The header {0} can be sent only once.")]
    HeaderTwice(String),
    #[error("TinyToys sets {0} itself. Remove the header.")]
    HeaderOwned(String),
    #[error("The GraphQL variables are not valid JSON.")]
    GraphqlVariables,
    #[error("The user name can't contain a colon.")]
    UserNameColon,
    #[error("A form body can't hold a file. Use Multipart.")]
    FormFile,
    #[error("No value on this PC for the {0}.")]
    NoStoredSecret(&'static str),
}

/// What a request is assembled from. Nothing here does IO; the closures look up what the
/// caller keeps.
pub struct Input<'a> {
    pub request: &'a Request,
    pub collection: Option<&'a Collection>,
    /// The folders the request is in, outermost first.
    pub folders: &'a [&'a Folder],
    pub variables: &'a Variables,
    pub dynamic: &'a Dynamic,
    /// The stored value behind `{ secret = "<key>" }`.
    pub stored_secret: &'a dyn Fn(&str) -> Option<String>,
    /// The `Cookie` value of the jar for a URL. Asked again after every redirect.
    pub cookies: &'a dyn Fn(&Url) -> Option<String>,
    /// [`USER_AGENT`] outside tests.
    pub user_agent: &'a str,
    /// The multipart boundary, random for each Send.
    pub boundary: &'a str,
}

/// Resolves variables, then builds method and URL, headers, auth, cookies and the automatic
/// headers in that order. Missing variables stay as written and are listed in the result.
pub fn assemble(input: &Input) -> Result<Wire, AssembleError> {
    let mut resolver = Resolver::new(input.variables, input.dynamic);
    let request = input.request;
    let method = method(&request.method)?;
    let mut url = url::build(&mut resolver, &request.url)?;
    let mut headers = headers::merged(&mut resolver, input)?;
    let applied = auth::apply(&mut resolver, input, &mut url, &headers)?;
    headers.extend(applied.header);
    let before = resolver.touched();
    let body = body::build(&mut resolver, &request.body, input.boundary)?;
    let body_tracked = resolver.touched() != before;

    let mut wire = Wire {
        method,
        url,
        headers,
        body: body.body,
        deferred: applied.deferred,
        api_key_header: applied.api_key_header,
        boundary: input.boundary.to_owned(),
        jar: !is_skipped(request, "Cookie"),
        missing: Vec::new(),
        used_secrets: Vec::new(),
        secrets: Default::default(),
        tracked: Default::default(),
        body_tracked,
    };
    wire.add_cookie(input.cookies);
    add_automatic(&mut wire, input, body.content_type)?;
    headers::check(&wire.headers)?;
    wire.missing = resolver.missing().to_vec();
    wire.used_secrets = resolver.used_secrets().to_vec();
    wire.secrets = resolver.secrets().clone();
    wire.tracked = resolver.tracked().clone();
    wire.register_secrets();
    Ok(wire)
}

fn is_skipped(request: &Request, name: &str) -> bool {
    request
        .skip_headers
        .iter()
        .any(|skip| skip.eq_ignore_ascii_case(name))
}

/// `Content-Type`, `User-Agent` and `Accept-Encoding`, each only if neither typed nor unchecked.
fn add_automatic(
    wire: &mut Wire,
    input: &Input,
    content_type: Option<Marked>,
) -> Result<(), AssembleError> {
    let events = wire.headers.iter().any(|header| {
        let value = header.value.expose().to_ascii_lowercase();
        header.is("Accept") && value.contains("text/event-stream")
    });
    let encoding = if events {
        STREAM_ENCODING
    } else {
        ACCEPT_ENCODING
    };
    let automatic = [
        ("Content-Type", content_type),
        ("User-Agent", Some(Marked::plain(input.user_agent))),
        ("Accept-Encoding", Some(Marked::plain(encoding))),
    ];
    for (name, value) in automatic {
        if let Some(value) = value
            && !wire.has_header(name)
            && !is_skipped(input.request, name)
        {
            wire.headers
                .push(Header::new(name, value, HeaderSource::Auto)?);
        }
    }
    Ok(())
}

/// An RFC 9110 token. WinHTTP upper-cases some known methods, so this does too.
fn method(method: &str) -> Result<String, AssembleError> {
    if !headers::is_token(method) {
        return Err(AssembleError::Method);
    }
    if method.eq_ignore_ascii_case("CONNECT") {
        return Err(AssembleError::Connect);
    }
    let known = ["GET", "POST", "PUT", "DELETE", "OPTIONS", "HEAD"];
    Ok(known
        .iter()
        .find(|known| known.eq_ignore_ascii_case(method))
        .map_or(method, |known| *known)
        .to_owned())
}

#[cfg(test)]
mod tests;
