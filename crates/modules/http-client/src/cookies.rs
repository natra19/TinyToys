//! The jar one request uses: of its collection and environment, or the one of unsaved
//! requests. The jars themselves are in `trust::local::Kept`, under its lock.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tt_http::assemble::Url;
use tt_http::cookies::JarKey;
use tt_http::store::trust::CollectionKey;

use crate::adapters::now_ms;
use crate::request::prepare::Scope;
use crate::trust::local::{Flight, Shared};

/// Which jar a request with this scope uses.
pub(crate) fn key_of(scope: &Scope) -> JarKey {
    match &scope.own {
        Some(key) => JarKey::Collection {
            key: key.clone(),
            environment: scope.environment.clone(),
        },
        // unsaved requests: one jar, and one for each shared environment they use
        None if scope.environment.is_empty() => JarKey::Unsaved,
        None => JarKey::Collection {
            key: CollectionKey::globals(),
            environment: scope.environment.clone(),
        },
    }
}

#[derive(Clone)]
pub(crate) struct Jar {
    shared: Shared,
    key: JarKey,
    /// Set by the first cookie stored, so that the file is written then.
    changed: Arc<AtomicBool>,
    /// Set for a request that is out: its environment may be renamed or deleted meanwhile.
    flight: Option<Flight>,
}

impl Jar {
    pub(crate) fn new(shared: Shared, key: JarKey) -> Self {
        Self {
            shared,
            key,
            changed: Arc::default(),
            flight: None,
        }
    }

    pub(crate) fn following(mut self, flight: Flight) -> Self {
        self.flight = Some(flight);
        self
    }

    /// The jar by the environment's present name; `None` once it is deleted. Ask only while
    /// the lock is held, so that no rename comes between.
    fn key_now(&self) -> Option<JarKey> {
        match (&self.flight, &self.key) {
            (Some(flight), JarKey::Collection { key, .. }) => {
                flight.environment().map(|environment| JarKey::Collection {
                    key: key.clone(),
                    environment,
                })
            }
            _ => Some(self.key.clone()),
        }
    }

    pub(crate) fn header(&self, url: &Url) -> Option<String> {
        let mut kept = self.shared.lock();
        let key = self.key_now()?;
        kept.jars_of(&key).header(&key, url, now_ms() / 1000)
    }

    pub(crate) fn store(&self, url: &Url, set_cookie: &str) {
        let mut kept = self.shared.lock();
        let Some(key) = self.key_now() else { return };
        if kept
            .jars_of(&key)
            .store(&key, url, set_cookie, now_ms() / 1000)
        {
            self.changed.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the jars changed since this was asked last.
    pub(crate) fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::Relaxed)
    }
}
