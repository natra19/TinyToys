//! What is kept beside the values: the facts about a captured value, the hosts allowed for one
//! without the value, and the files a collection may send.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{SecretName, Secrets, file_text, map_key};
use crate::store::names::RelPath;
use crate::store::trust::CollectionKey;

/// `Always allow this host` for a captured value: it belongs to the variable, its environment
/// and the server the value came from, so it outlives the value itself.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Allowed {
    name: SecretName,
    server: String,
    origin: String,
}

impl Allowed {
    pub(super) fn is_of(&self, environment: &str) -> bool {
        matches!(&self.name, SecretName::Captured { environment: of, .. } if of == environment)
    }

    /// The same after the environment `from` became `to`.
    pub(super) fn renamed(mut self, from: &str, to: &str) -> Self {
        if let SecretName::Captured { environment, .. } = &mut self.name
            && environment == from
        {
            to.clone_into(environment);
        }
        self
    }
}

/// A pass for a file is `path|what for`; this is the start of what a request is allowed.
const REQUEST: &str = "|request:";

/// The request file a pass is for.
fn request_of(pass: &str) -> Option<RelPath> {
    let (_, what) = pass.split_once(REQUEST)?;
    RelPath::parse(what.split('|').next()?)
}

impl Secrets {
    /// What a capture knows about the value it just stored: where in the response it was read,
    /// and whether it may go to any host (a status code).
    pub fn note_capture(
        &mut self,
        key: &CollectionKey,
        name: &SecretName,
        from: &str,
        anywhere: bool,
    ) {
        if let Some(record) = self
            .collections
            .get_mut(&map_key(key))
            .and_then(|contents| contents.values.get_mut(name))
        {
            record.from = Some(from.to_owned());
            record.anywhere = anywhere;
        }
    }

    pub fn captured_from(&self, key: &CollectionKey, name: &SecretName) -> Option<&str> {
        self.record(key, name)?.from.as_deref()
    }

    /// Only a captured value can be free: nothing else reads the mark.
    pub fn goes_anywhere(&self, key: &CollectionKey, name: &SecretName) -> bool {
        matches!(name, SecretName::Captured { .. })
            && self.record(key, name).is_some_and(|record| record.anywhere)
    }

    /// The server this very value came from, as `scheme://host:port`.
    pub fn server(&self, key: &CollectionKey, name: &SecretName) -> Option<&str> {
        self.record(key, name)?.server.as_deref()
    }

    /// Records `origin` for the variable while its value is from `server`.
    pub fn allow_captured(
        &mut self,
        key: &CollectionKey,
        name: &SecretName,
        server: &str,
        origin: &str,
    ) {
        self.contents(key).allowed.insert(Allowed {
            name: name.clone(),
            server: server.to_owned(),
            origin: origin.to_owned(),
        });
    }

    /// The hosts allowed for the variable while its value is from `server`.
    pub fn captured_hosts(
        &self,
        key: &CollectionKey,
        name: &SecretName,
        server: &str,
    ) -> Vec<&str> {
        self.collections
            .get(&map_key(key))
            .into_iter()
            .flat_map(|contents| &contents.allowed)
            .filter(|allowed| allowed.name == *name && allowed.server == server)
            .map(|allowed| allowed.origin.as_str())
            .collect()
    }

    /// An environment is gone: what was allowed for its captured values goes with it.
    pub fn forget_allowed(&mut self, key: &CollectionKey, environment: &str) {
        if let Some(contents) = self.collections.get_mut(&map_key(key)) {
            contents
                .allowed
                .retain(|allowed| !allowed.is_of(environment));
        }
    }

    /// Whether anything is kept for the collection.
    pub fn holds(&self, key: &CollectionKey) -> bool {
        self.collections.contains_key(&map_key(key))
    }

    /// `path` is the final path of the opened file.
    pub fn allows_file(&self, key: &CollectionKey, path: &Path) -> bool {
        self.collections
            .get(&map_key(key))
            .is_some_and(|contents| contents.files.contains(&file_text(path)))
    }

    /// The user chose or allowed this file on this PC.
    pub fn allow_file(&mut self, key: &CollectionKey, path: &Path) {
        self.contents(key).files.insert(file_text(path));
    }

    /// Whether a pass starting with `path|` is kept.
    pub fn allows_file_starting(&self, key: &CollectionKey, path: &Path) -> bool {
        let start = format!("{}|", file_text(path));
        self.collections
            .get(&map_key(key))
            .is_some_and(|contents| contents.files.iter().any(|pass| pass.starts_with(&start)))
    }

    pub fn disallow_file(&mut self, key: &CollectionKey, path: &Path) {
        if let Some(contents) = self.collections.get_mut(&map_key(key)) {
            contents.files.remove(&file_text(path));
        }
    }

    /// The request at `rel`, or every request below it, was deleted or moved: what was picked
    /// for it is forgotten. True if there was any.
    pub fn drop_request_files(&mut self, key: &CollectionKey, rel: &RelPath) -> bool {
        let Some(contents) = self.collections.get_mut(&map_key(key)) else {
            return false;
        };
        let before = contents.files.len();
        contents
            .files
            .retain(|pass| !request_of(pass).is_some_and(|path| path.starts_with(rel)));
        contents.files.len() != before
    }
}
