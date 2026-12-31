//! From a tab to what the exchange needs, and every reason not to send. What has to be asked
//! first (a secret to a new host, a file) is asked by the window, with `trust`; an OAuth token
//! is put on by the window too (`window::oauth`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use tt_core::settings::{HttpClient as Stored, ProxyMode};
use tt_http::assemble::{self, DeferredAuth, Input, Origin, USER_AGENT, Url, Wire, WireBody};
use tt_http::auth::oauth::Tokens;
use tt_http::auth::sigv4;
use tt_http::model::{Body, Capture, Collection, Folder, HttpVersion, Request};
use tt_http::multipart;
use tt_http::store::limits::check_request;
use tt_http::store::local::LocalProxy;
use tt_http::store::trust::CollectionKey;
use tt_http::vars::{Dynamic, Variables};
use tt_win::http::Proxy;

use super::Draft;
use super::body::{body_text, set_body_text};
use super::edit::MAX_EDITED;
use crate::adapters;
use crate::cookies::Jar;
use crate::trust::files::Ready;
use crate::trust::{SecretRef, secret_refs};

pub(crate) const BAD_PROXY: &str = "This is not a valid proxy address.";
pub(crate) const NO_CERTIFICATE: &str = "Choose a client certificate first.";

/// What a request can see (`environments::scope`): an unsaved one has only `Globals`. Holds
/// secrets: never print it.
#[derive(Default)]
pub(crate) struct Scope {
    pub(crate) variables: Variables,
    pub(crate) collection: Option<Collection>,
    /// Outermost first.
    pub(crate) folders: Vec<Folder>,
    /// The stored values behind `{ secret = … }`.
    pub(crate) stored: HashMap<String, String>,
    pub(crate) key: Option<CollectionKey>,
    /// Where captured values and cookies are kept: `key`, or for a collection without an id
    /// one of its folder that is never written. `None` without a collection.
    pub(crate) own: Option<CollectionKey>,
    pub(crate) root: Option<PathBuf>,
    /// Stem of the active environment's file, `""` for none.
    pub(crate) environment: String,
    /// Titles of environments and folders, for the variable card.
    pub(crate) names: HashMap<String, String>,
    /// A file it inherits from can't be read: the message.
    pub(crate) broken: Option<String>,
    /// The cookie jar of this collection and environment.
    pub(crate) jar: Option<Jar>,
}

/// A request ready to leave. Holds secrets: never print it.
pub(crate) struct Prepared {
    pub(crate) wire: Wire,
    pub(crate) timeout: Duration,
    pub(crate) follow: bool,
    pub(crate) http2: bool,
    pub(crate) proxy: Proxy,
    /// Origins whose certificate is not checked.
    pub(crate) unchecked: BTreeSet<String>,
    /// The stored secrets it carries: what a redirect to another host asks about.
    pub(crate) secrets: Vec<SecretRef>,
    /// The files of the body as written, variables filled in, in the order they are sent;
    /// opened by `trust::files::gate`.
    pub(crate) body_files: Vec<String>,
    /// What the gate opened so far, one for each of `body_files`.
    pub(crate) files: Vec<Ready>,
    pub(crate) jar: Option<Jar>,
    pub(crate) captures: Vec<Capture>,
    /// Where captured values belong: the collection and the environment.
    pub(crate) holder: (CollectionKey, String),
    /// The OAuth token and its key, for a redirect that dropped the header.
    pub(crate) token: Option<(Tokens, String)>,
    /// The `Authorization` value the token became.
    pub(crate) bearer: Option<String>,
    /// The origin and thumbprint of the chosen client certificate.
    pub(crate) certificate: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Message(String),
    /// The names without a value: ask before sending as written.
    Missing(Vec<String>),
}

/// `https://host:port`, the form `certificate_off` is kept in.
pub(crate) fn origin_text(origin: &Origin) -> String {
    let scheme = if origin.https { "https" } else { "http" };
    format!("{scheme}://{}:{}", origin.host, origin.port)
}

/// Calls `use_it` with what assembly reads of `scope`.
pub(crate) fn with_input<T>(
    request: &Request,
    scope: &Scope,
    use_it: impl FnOnce(&Input<'_>) -> T,
) -> T {
    let dynamic = Dynamic::new(adapters::now_ms(), adapters::random());
    let boundary = adapters::boundary();
    let stored = |key: &str| scope.stored.get(key).cloned();
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    let cookies = |url: &Url| scope.jar.as_ref().and_then(|jar| jar.header(url));
    use_it(&Input {
        request,
        collection: scope.collection.as_ref(),
        folders: &folders,
        variables: &scope.variables,
        dynamic: &dynamic,
        stored_secret: &stored,
        cookies: &cookies,
        user_agent: USER_AGENT,
        boundary: &boundary,
    })
}

/// Assembles the request as it is now. `send` errors are the caller's to show.
pub(crate) fn assembled(request: &Request, scope: &Scope) -> Result<Wire, assemble::AssembleError> {
    with_input(request, scope, assemble::assemble)
}

/// Assembly for what the window shows while a request is edited, on the UI thread: nothing
/// above the limits, and without a body too large to edit (a Send still looks at it).
pub(crate) fn glanced(request: &Request, scope: &Scope) -> Option<Wire> {
    check_request(request).ok()?;
    let variables = match &request.body {
        Body::Graphql { variables, .. } => variables.len(),
        _ => 0,
    };
    if body_text(&request.body).len().max(variables) <= MAX_EDITED {
        return assembled(request, scope).ok();
    }
    let mut light = request.clone();
    set_body_text(&mut light.body, "");
    if let Body::Graphql { variables, .. } = &mut light.body {
        variables.clear();
    }
    assembled(&light, scope).ok()
}

/// Where a request goes, variables filled in, when its URL can be read.
pub(crate) fn address(request: &Request, scope: &Scope) -> Option<Url> {
    // the body and headers do not matter, and may be refused for other reasons
    let mut bare = super::empty_request();
    request.url.clone_into(&mut bare.url);
    assembled(&bare, scope).ok().map(|wire| wire.url)
}

/// The origin a request goes to, when its URL can be read.
pub(crate) fn origin(request: &Request, scope: &Scope) -> Option<String> {
    // the body and headers do not matter, and may be refused for other reasons
    let mut bare = super::empty_request();
    request.url.clone_into(&mut bare.url);
    assembled(&bare, scope)
        .ok()
        .map(|wire| origin_text(&wire.url.origin()))
}

pub(crate) fn proxy(draft: &Draft, stored: &Stored) -> Result<Proxy, Refusal> {
    let address = match &draft.local.proxy {
        Some(LocalProxy::None) => return Ok(Proxy::None),
        Some(LocalProxy::Manual(address)) => address,
        None => match stored.proxy {
            ProxyMode::System => return Ok(Proxy::System),
            ProxyMode::None => return Ok(Proxy::None),
            ProxyMode::Manual => &stored.proxy_address,
        },
    };
    // an empty or unreadable address must never mean a direct connection
    if address.is_empty() || !Stored::takes_proxy_address(address) {
        return Err(Refusal::Message(BAD_PROXY.to_owned()));
    }
    Ok(Proxy::Manual(address.clone()))
}

/// What a sign-in that happens while sending needs, checked before anything goes out. The
/// second value is the chosen client certificate of this origin.
fn sign_in(wire: &Wire, draft: &Draft) -> Result<Option<(String, String)>, Refusal> {
    match &wire.deferred {
        Some(DeferredAuth::Aws { .. }) => {
            // a missing field is told now, not after the body was read
            sigv4::sign_wire(&mut wire.clone(), "", 0)
                .map_err(|e| Refusal::Message(e.to_string()))?;
            Ok(None)
        }
        Some(DeferredAuth::ClientCert) => {
            let origin = origin_text(&wire.url.origin());
            match draft.local.client_certificates.get(&origin) {
                Some(thumbprint) => Ok(Some((origin, thumbprint.clone()))),
                None => Err(Refusal::Message(NO_CERTIFICATE.to_owned())),
            }
        }
        Some(DeferredAuth::OAuth2(_) | DeferredAuth::Digest { .. }) | None => Ok(None),
    }
}

/// The paths of the files a body reads, in the order they are sent.
fn body_files(wire: &Wire) -> Result<Vec<String>, Refusal> {
    match &wire.body {
        WireBody::File { path } => Ok(vec![path.expose().to_owned()]),
        WireBody::Multipart(parts) => {
            let paths: Vec<String> = multipart::file_paths(parts)
                .map(|path| path.expose().to_owned())
                .collect();
            // what can never be encoded is refused before anything is opened
            multipart::layout(parts, &multipart::boundary_of(wire), &vec![0; paths.len()])
                .map_err(|e| Refusal::Message(e.to_string()))?;
            Ok(paths)
        }
        WireBody::None | WireBody::Text(_) => Ok(Vec::new()),
    }
}

/// `as_written`: the user chose to send with missing values.
pub(crate) fn prepare(
    draft: &Draft,
    stored: &Stored,
    scope: &Scope,
    as_written: bool,
) -> Result<Prepared, Refusal> {
    if let Some(reason) = &scope.broken {
        return Err(Refusal::Message(reason.clone()));
    }
    let wire = assembled(&draft.request, scope).map_err(|e| Refusal::Message(e.to_string()))?;
    let certificate = sign_in(&wire, draft)?;
    if !wire.missing.is_empty() && !as_written {
        return Err(Refusal::Missing(wire.missing.clone()));
    }
    let settings = &draft.request.settings;
    let timeout = settings.timeout_ms.map_or_else(
        || Duration::from_secs(u64::from(stored.timeout_seconds)),
        |ms| Duration::from_millis(u64::from(ms.max(1000))),
    );
    Ok(Prepared {
        proxy: proxy(draft, stored)?,
        timeout,
        follow: settings.follow_redirects.unwrap_or(stored.follow_redirects),
        http2: settings.http_version == HttpVersion::Automatic,
        unchecked: draft.local.certificate_off.clone(),
        secrets: secret_refs(scope, &wire.used_secrets),
        body_files: body_files(&wire)?,
        files: Vec::new(),
        jar: scope.jar.clone(),
        captures: draft.request.captures.clone(),
        holder: (
            scope.own.clone().unwrap_or_else(CollectionKey::globals),
            scope.environment.clone(),
        ),
        token: None,
        bearer: None,
        certificate,
        wire,
    })
}
