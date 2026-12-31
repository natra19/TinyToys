//! `secrets.bin` and `state.toml` as the window holds them. The disk thread changes them while
//! files move, the UI thread reads them: one lock, never held across a call out.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use tt_http::cookies::{JarKey, Jars};
use tt_http::store::RelPath;
use tt_http::store::local::{LocalStore, SecretName, Secrets, State};
use tt_http::store::trust::CollectionKey;

use crate::adapters::Dpapi;
use crate::collections::stem;

/// Stands for the id of a collection that has none. No file can name it by chance.
const NO_ID: &str = "\u{1}no-id";

/// The key the cookies and captured values of the collection at `root` are kept under. One
/// without an id gets a key of its folder, and nothing under it is written to disk.
pub(crate) fn own_key(key: Option<CollectionKey>, root: &Path) -> Option<CollectionKey> {
    key.or_else(|| CollectionKey::new(NO_ID, root))
}

/// Whether what is kept under `key` lives only as long as the window.
pub(crate) fn passing(key: &CollectionKey) -> bool {
    key.id() == NO_ID
}

/// The environment's file stem, for a path that names one.
pub(crate) fn environment_of(rel: &RelPath) -> Option<&str> {
    let parts = rel.parts();
    (parts.len() == 2 && parts[0] == "environments").then(|| stem(rel.name()))
}

fn jar_of(key: &CollectionKey, environment: &str) -> JarKey {
    JarKey::Collection {
        key: key.clone(),
        environment: environment.to_owned(),
    }
}

/// The environment of a request that is out, by the name it has now.
#[derive(Clone)]
pub(crate) struct Flight(Arc<Mutex<Option<String>>>);

impl Flight {
    /// `None` once the environment is deleted: what comes back for it is dropped.
    pub(crate) fn environment(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

pub(crate) struct Kept {
    pub(crate) secrets: Secrets,
    pub(crate) state: State,
    /// Values captured `Until closed`, with the server that sent each. Never written.
    pub(crate) session: Secrets,
    /// The cookie jars; `cookies.bin`.
    pub(crate) jars: Jars,
    /// `cookies.bin` could not be read: it is never written over.
    pub(crate) jars_blocked: bool,
    /// The jars of collections without an id. Never written.
    pub(crate) passing_jars: Jars,
    /// The requests that are out.
    flights: Vec<(CollectionKey, Weak<Mutex<Option<String>>>)>,
}

impl Kept {
    /// The jars `key` is one of.
    pub(crate) fn jars_of(&mut self, key: &JarKey) -> &mut Jars {
        match key {
            JarKey::Collection { key, .. } if passing(key) => &mut self.passing_jars,
            _ => &mut self.jars,
        }
    }

    /// Follows the environment of a request that is about to leave.
    pub(crate) fn follow(&mut self, own: &CollectionKey, environment: &str) -> Flight {
        self.flights.retain(|(_, held)| held.strong_count() > 0);
        let held = Arc::new(Mutex::new(Some(environment.to_owned())));
        self.flights.push((own.clone(), Arc::downgrade(&held)));
        Flight(held)
    }

    /// The requests out for `environment` of `own` are for `now` from here on.
    fn redirect(&self, own: &CollectionKey, environment: &str, now: Option<&str>) {
        for held in self
            .flights
            .iter()
            .filter(|(key, _)| key == own)
            .filter_map(|(_, held)| held.upgrade())
        {
            let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
            if held.as_deref() == Some(environment) {
                *held = now.map(str::to_owned);
            }
        }
    }

    /// What belongs to an environment follows it to its new name: captured values kept in
    /// memory and cookies. What is on disk about it, `tt-http` moves.
    pub(crate) fn environment_moved(&mut self, own: &CollectionKey, from: &RelPath, to: &RelPath) {
        self.session.moved(own, from, to);
        if let (Some(from), Some(to)) = (environment_of(from), environment_of(to)) {
            let (from, to) = (jar_of(own, from), jar_of(own, to));
            self.jars_of(&from).renamed(&from, &to);
        }
        if let (Some(from), Some(to)) = (environment_of(from), environment_of(to)) {
            self.redirect(own, from, Some(to));
        }
    }

    /// A shared environment is deleted: its values, and in every collection its captured values
    /// and cookies.
    pub(crate) fn shared_gone(&mut self, id: &str) {
        self.secrets.remove_shared(id);
        self.session.drop_environment(id);
        self.jars.forget_environment(id);
        self.passing_jars.forget_environment(id);
        for held in self.flights.iter().filter_map(|(_, held)| held.upgrade()) {
            let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
            if held.as_deref() == Some(id) {
                *held = None;
            }
        }
    }

    /// An environment is gone: its captured values and cookies go with it.
    pub(crate) fn environment_gone(&mut self, own: &CollectionKey, environment: &str) {
        for store in [&mut self.session, &mut self.secrets] {
            let captured: Vec<SecretName> = store
                .names(own)
                .into_iter()
                .filter(|name| {
                    matches!(name, SecretName::Captured { environment: of, .. } if of == environment)
                })
                .cloned()
                .collect();
            for name in captured {
                store.remove(own, &name);
            }
            store.forget_allowed(own, environment);
        }
        let jar = jar_of(own, environment);
        self.jars_of(&jar).clear(&jar);
        self.redirect(own, environment, None);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Option<Kept>>>);

impl Shared {
    /// What is held; empty until the files were read.
    pub(crate) fn lock(&self) -> Guard<'_> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.get_or_insert_with(|| Kept {
            secrets: Secrets::default(),
            state: State::default(),
            session: Secrets::default(),
            jars: Jars::default(),
            jars_blocked: false,
            passing_jars: Jars::default(),
            flights: Vec::new(),
        });
        Guard(held)
    }
}

pub(crate) struct Guard<'a>(MutexGuard<'a, Option<Kept>>);

impl std::ops::Deref for Guard<'_> {
    type Target = Kept;

    fn deref(&self) -> &Kept {
        // filled by `lock`
        self.0.as_ref().expect("invariant: filled when locked")
    }
}

impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Kept {
        self.0.as_mut().expect("invariant: filled when locked")
    }
}

/// Writes both files. A blocked (unreadable) file is left as it is.
pub(crate) fn save(store: &LocalStore<Dpapi>, shared: &Shared) -> bool {
    let kept = shared.lock();
    let secrets = store.save_secrets(&kept.secrets);
    let state = store.save_state(&kept.state);
    for error in [&secrets, &state]
        .into_iter()
        .filter_map(|r| r.as_ref().err())
    {
        tracing::warn!(%error, "local data not stored");
    }
    secrets.is_ok() && state.is_ok()
}

/// Writes `cookies.bin`.
pub(crate) fn save_cookies(store: &LocalStore<Dpapi>, shared: &Shared) -> bool {
    let bytes = {
        let kept = shared.lock();
        if kept.jars_blocked {
            return true;
        }
        kept.jars.encode()
    };
    let saved = bytes
        .map_err(|_| ())
        .and_then(|bytes| store.save_cookies(&bytes).map_err(|_| ()));
    if saved.is_err() {
        tracing::warn!("cookies not stored");
    }
    saved.is_ok()
}
