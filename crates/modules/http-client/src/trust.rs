//! The guard of a collection from someone else: what has to be asked before a stored secret
//! reaches a host, or a file is read and sent. Every way out goes through [`verdict`] or
//! [`files::gate`]; both fail closed.

pub(crate) mod files;
pub(crate) mod local;
pub(crate) mod text;

#[cfg(test)]
mod tests;

use tt_http::assemble::Origin;
use tt_http::auth::oauth::TOKEN_FIELD;
use tt_http::store::local::{OriginDecision, SecretName, Secrets, is_shared};
use tt_http::store::trust::CollectionKey;
use tt_http::vars::{Origin as Place, SecretUse};

use crate::request::prepare::{Scope, origin_text};
use local::Kept;

/// One stored secret a request uses, as the trust store knows it.
#[derive(Clone)]
pub(crate) struct SecretRef {
    pub(crate) key: CollectionKey,
    pub(crate) name: SecretName,
    /// As the request names it. Written by whoever wrote the collection.
    pub(crate) label: String,
    /// The value that went into the request, set by [`stamp`]; the stored one may have been
    /// replaced since. Kept in memory only.
    pub(crate) value: Option<String>,
    /// For a captured value: the server it came from, and the source as its row wrote it.
    pub(crate) server: Option<String>,
    pub(crate) from: Option<String>,
}

impl SecretRef {
    pub(crate) fn new(key: CollectionKey, name: SecretName, label: String) -> Self {
        Self {
            key,
            name,
            label,
            value: None,
            server: None,
            from: None,
        }
    }

    pub(crate) fn is_captured(&self) -> bool {
        matches!(self.name, SecretName::Captured { .. })
    }
}

/// Notes what each ref stands for now. Called when the request is made, before anything can
/// replace a value.
pub(crate) fn stamp(kept: &Kept, refs: &mut [SecretRef]) {
    for used in refs {
        let store = held(kept, used);
        used.value = store.value(&used.key, &used.name).map(str::to_owned);
        used.server = store.server(&used.key, &used.name).map(str::to_owned);
        used.from = store
            .captured_from(&used.key, &used.name)
            .map(str::to_owned);
    }
}

/// Whether the stored value is no longer the one the request holds.
fn replaced(kept: &Kept, used: &SecretRef) -> bool {
    held(kept, used).value(&used.key, &used.name) != used.value.as_deref()
}

/// A place nothing is stored under: asking about it always asks.
fn unknown() -> (CollectionKey, SecretName) {
    (CollectionKey::globals(), SecretName::Auth(String::new()))
}

fn variable(scope: &Scope, name: &str) -> (CollectionKey, SecretName) {
    let own = |secret: SecretName| scope.key.clone().map_or_else(unknown, |key| (key, secret));
    let name_text = name.to_owned();
    match scope.variables.places(name).first().map(|(place, _)| place) {
        // a request without a collection keeps its captures beside `Globals`
        Some(Place::Captured) => (
            scope.own.clone().unwrap_or_else(CollectionKey::globals),
            SecretName::Captured {
                environment: scope.environment.clone(),
                name: name_text,
            },
        ),
        Some(Place::Environment(environment)) => {
            let secret = SecretName::EnvironmentVariable {
                environment: environment.clone(),
                name: name_text,
            };
            // a shared one is kept beside `Globals`, whoever wrote the request
            if is_shared(environment) {
                (CollectionKey::globals(), secret)
            } else {
                own(secret)
            }
        }
        Some(Place::Folder(folder)) => own(SecretName::FolderVariable {
            folder: folder.clone(),
            name: name_text,
        }),
        Some(Place::Collection(_)) => own(SecretName::CollectionVariable(name_text)),
        Some(Place::Globals) => (CollectionKey::globals(), SecretName::Global(name_text)),
        None => unknown(),
    }
}

/// The stored secrets behind what assembly says it used.
pub(crate) fn secret_refs(scope: &Scope, uses: &[SecretUse]) -> Vec<SecretRef> {
    uses.iter()
        .map(|used| {
            let ((key, name), label) = match used {
                SecretUse::Variable(name) => (variable(scope, name), name.clone()),
                SecretUse::Auth { field, key } if *field == TOKEN_FIELD => (
                    // an unsaved request keeps its tokens beside `Globals`
                    (
                        scope.key.clone().unwrap_or_else(CollectionKey::globals),
                        SecretName::Token(key.clone()),
                    ),
                    (*field).to_owned(),
                ),
                SecretUse::Auth { field, key } => (
                    scope.key.clone().map_or_else(unknown, |collection| {
                        (collection, SecretName::Auth(key.clone()))
                    }),
                    (*field).to_owned(),
                ),
            };
            SecretRef::new(key, name, label)
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Verdict {
    /// The secrets the user has to decide about.
    pub(crate) ask: Vec<SecretRef>,
    /// Typed here and never sent: bound to this host when the request goes out.
    pub(crate) bind: Vec<SecretRef>,
    /// The hosts the asked ones went to before.
    pub(crate) used_before: Vec<String>,
}

/// Where the value behind `used` lives: one captured `Until closed` is in memory only.
pub(crate) fn held<'a>(kept: &'a Kept, used: &SecretRef) -> &'a Secrets {
    if kept.session.value(&used.key, &used.name).is_some() {
        &kept.session
    } else {
        &kept.secrets
    }
}

/// The hosts `Always allow this host` recorded for a captured variable while its value is
/// from the server this one came from. They are on disk even when the value is not.
fn allowed_hosts<'a>(kept: &'a Kept, used: &SecretRef) -> Vec<&'a str> {
    let Some(server) = used.server.as_deref().filter(|_| used.is_captured()) else {
        return Vec::new();
    };
    [&kept.secrets, &kept.session]
        .into_iter()
        .flat_map(|store| store.captured_hosts(&used.key, &used.name, server))
        .collect()
}

fn decide(kept: &Kept, used: &SecretRef, origin: &Origin) -> OriginDecision {
    // nothing is known about a value that is in the request and no longer stored
    if replaced(kept, used) {
        return OriginDecision::Ask {
            used_before: Vec::new(),
        };
    }
    let store = held(kept, used);
    // a captured status code, or a host allowed for the variable
    if store.goes_anywhere(&used.key, &used.name) {
        return OriginDecision::Allowed;
    }
    let allowed = allowed_hosts(kept, used);
    if allowed.contains(&origin_text(origin).as_str()) {
        return OriginDecision::Allowed;
    }
    match store.decide(&used.key, &used.name, origin) {
        OriginDecision::Ask { mut used_before } => {
            used_before.extend(allowed.into_iter().map(str::to_owned));
            OriginDecision::Ask { used_before }
        }
        other => other,
    }
}

pub(crate) fn verdict(kept: &Kept, refs: &[SecretRef], origin: &Origin) -> Verdict {
    let mut verdict = Verdict::default();
    for used in refs {
        match decide(kept, used, origin) {
            OriginDecision::Allowed => {}
            OriginDecision::BindFirst => verdict.bind.push(used.clone()),
            OriginDecision::Ask { used_before } => {
                verdict.used_before.extend(used_before);
                verdict.ask.push(used.clone());
            }
        }
    }
    verdict.used_before.sort();
    verdict.used_before.dedup();
    verdict
}

/// Whether a redirect may carry these to `origin` without a question. Nothing is bound on the
/// way: a host the server picked was never the user's first choice.
pub(crate) fn allowed_on(kept: &Kept, refs: &[SecretRef], origin: &Origin) -> bool {
    !refs.is_empty()
        && refs
            .iter()
            .all(|used| decide(kept, used, origin) == OriginDecision::Allowed)
}

/// Records the host for these secrets.
pub(crate) fn allow(kept: &mut Kept, refs: &[SecretRef], origin: &Origin) {
    for used in refs {
        if let Some(server) = used.server.as_deref().filter(|_| used.is_captured()) {
            // nothing of a collection without an id is written
            let store = if local::passing(&used.key) {
                &mut kept.session
            } else {
                &mut kept.secrets
            };
            store.allow_captured(&used.key, &used.name, server, &origin_text(origin));
        }
        // the host was judged for the value in the request, not for its replacement
        if replaced(kept, used) {
            continue;
        }
        // only one of the two holds the value
        kept.session.allow(&used.key, &used.name, origin);
        kept.secrets.allow(&used.key, &used.name, origin);
    }
}

/// `https://host:port` as the dialog names it. `shown` is the host with any secret part
/// already hidden.
pub(crate) fn origin_shown(origin: &Origin, host_shown: &str) -> String {
    let real = origin_text(origin);
    let scheme = real.split_once("://").map_or("https", |(scheme, _)| scheme);
    format!("{scheme}://{}", text::host(host_shown))
}
