//! `secrets.bin`: secret values, OAuth tokens, `Globals`, kept captures and what the user
//! allowed. Encrypted as a whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::assemble::Origin;
use crate::store::load::{ENVIRONMENTS, stem};
use crate::store::names::RelPath;
use crate::store::trust::{CollectionKey, simplified};

mod captured;
mod shared;
use captured::Allowed;
pub use shared::{SHARED_PREFIX, SharedEnvironment, SharedVariable, is_shared};

const VERSION: u32 = 1;

/// Which secret of a collection. Folders are named by their relative path, environments by the
/// stem of their file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecretName {
    CollectionVariable(String),
    FolderVariable {
        folder: String,
        name: String,
    },
    EnvironmentVariable {
        environment: String,
        name: String,
    },
    /// `{ secret = "<16 hex>" }` of an Auth tab.
    Auth(String),
    /// An OAuth token, under a key of the caller's.
    Token(String),
    Captured {
        environment: String,
        name: String,
    },
    /// Only under [`CollectionKey::globals`].
    Global(String),
}

impl fmt::Debug for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretName(..)")
    }
}

/// Where a value came from.
pub enum Source<'a> {
    /// Typed by the user on this PC.
    Typed,
    /// Sent by this server: no need to ask before it goes back there.
    Server(&'a Origin),
    /// Imported, or anything else.
    Other,
}

/// What to do before a secret goes to an origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OriginDecision {
    Allowed,
    /// Typed here and never sent: record the origin with [`Secrets::allow`] and send.
    BindFirst,
    /// `Send a secret to a new host?`
    Ask {
        used_before: Vec<String>,
    },
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Record {
    value: String,
    /// Shown as `••••••••`.
    hidden: bool,
    typed: bool,
    /// The server this very value came from.
    server: Option<String>,
    origins: BTreeSet<String>,
    /// Where in a response a captured value was read.
    #[serde(default)]
    from: Option<String>,
    /// A captured status code: free on every host.
    #[serde(default)]
    anywhere: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Bucket {
    key: Option<CollectionKey>,
    values: Vec<(SecretName, Record)>,
    /// Files it may send, as `path|what for`.
    files: BTreeSet<String>,
    /// Hosts allowed for captured values, kept without the value.
    #[serde(default)]
    allowed: BTreeSet<Allowed>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    collections: Vec<Bucket>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shared: Vec<SharedEnvironment>,
}

/// Everything in `secrets.bin`. `Debug` prints nothing of it.
#[derive(Clone, Default)]
pub struct Secrets {
    collections: BTreeMap<(String, String), Contents>,
    /// The list of shared environments.
    shared: Vec<SharedEnvironment>,
}

#[derive(Clone, Default)]
struct Contents {
    values: BTreeMap<SecretName, Record>,
    files: BTreeSet<String>,
    allowed: BTreeSet<Allowed>,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secrets(..)")
    }
}

fn map_key(key: &CollectionKey) -> (String, String) {
    (key.id().to_owned(), key.root().to_owned())
}

fn origin_text(origin: &Origin) -> String {
    let scheme = if origin.https { "https" } else { "http" };
    format!("{scheme}://{}:{}", origin.host, origin.port)
}

/// Final paths carry the case of the disk; ours would not tell two files apart.
fn file_text(path: &Path) -> String {
    simplified(path).to_string_lossy().into_owned()
}

/// The environment whose file `rel` is.
fn environment_of(rel: &RelPath) -> Option<&str> {
    let parts = rel.parts();
    (parts.len() == 2 && parts[0] == ENVIRONMENTS).then(|| stem(&parts[1]))
}

impl Secrets {
    fn record(&self, key: &CollectionKey, name: &SecretName) -> Option<&Record> {
        self.collections.get(&map_key(key))?.values.get(name)
    }

    fn contents(&mut self, key: &CollectionKey) -> &mut Contents {
        self.collections.entry(map_key(key)).or_default()
    }

    pub fn value(&self, key: &CollectionKey, name: &SecretName) -> Option<&str> {
        self.record(key, name).map(|record| record.value.as_str())
    }

    pub fn is_hidden(&self, key: &CollectionKey, name: &SecretName) -> bool {
        self.record(key, name).is_some_and(|record| record.hidden)
    }

    /// The names a collection has values for.
    pub fn names(&self, key: &CollectionKey) -> Vec<&SecretName> {
        self.collections
            .get(&map_key(key))
            .map(|contents| contents.values.keys().collect())
            .unwrap_or_default()
    }

    /// Sets a value. The hosts allowed for a value belong to that value: another one keeps them
    /// only if the user typed both, or the same server sent both (a renewed token).
    pub fn set(
        &mut self,
        key: &CollectionKey,
        name: SecretName,
        value: &str,
        hidden: bool,
        source: Source<'_>,
    ) {
        let record = self.contents(key).values.entry(name).or_default();
        let typed = matches!(source, Source::Typed);
        let server = match source {
            Source::Server(origin) => Some(origin_text(origin)),
            Source::Typed | Source::Other => None,
        };
        let changed = record.value != value;
        let renewed = server.is_some() && record.server == server;
        if changed && !(typed && record.typed) && !renewed {
            record.origins.clear();
        }
        if changed {
            record.server.clone_from(&server);
            record.from = None;
            record.anywhere = false;
        }
        record.typed = typed || (!changed && record.typed);
        value.clone_into(&mut record.value);
        record.hidden = hidden;
        record.origins.extend(server);
    }

    pub fn remove(&mut self, key: &CollectionKey, name: &SecretName) {
        if let Some(contents) = self.collections.get_mut(&map_key(key)) {
            contents.values.remove(name);
        }
    }

    pub fn decide(
        &self,
        key: &CollectionKey,
        name: &SecretName,
        origin: &Origin,
    ) -> OriginDecision {
        let Some(record) = self.record(key, name) else {
            return OriginDecision::Ask {
                used_before: Vec::new(),
            };
        };
        if record.origins.contains(&origin_text(origin)) {
            OriginDecision::Allowed
        // what is usable in every collection always asks: `Globals` and shared environments
        } else if record.typed
            && record.origins.is_empty()
            && !matches!(name, SecretName::Global(_))
            && !(*key == CollectionKey::globals()
                && matches!(name, SecretName::EnvironmentVariable { .. }))
        {
            OriginDecision::BindFirst
        } else {
            OriginDecision::Ask {
                used_before: record.origins.iter().cloned().collect(),
            }
        }
    }

    /// `Always allow this host`, or the binding of a first send.
    pub fn allow(&mut self, key: &CollectionKey, name: &SecretName, origin: &Origin) {
        if let Some(contents) = self.collections.get_mut(&map_key(key))
            && let Some(record) = contents.values.get_mut(name)
        {
            record.origins.insert(origin_text(origin));
        }
    }

    /// The old folder of this collection id, if it is gone and `key`'s is new:
    /// `Is this the collection that was at <old path>?`
    pub fn moved_from(&self, key: &CollectionKey) -> Option<String> {
        if key.id().is_empty() || self.collections.contains_key(&map_key(key)) {
            return None;
        }
        self.collections
            .keys()
            .find(|(id, root)| id == key.id() && !Path::new(root).exists())
            .map(|(_, root)| root.clone())
    }

    /// `Yes, keep its secrets`: values and the hosts they may go to. Allowed files are asked
    /// for again. Refused while the old folder is still there (`old_is_gone`: asked of the file
    /// system by the caller, who holds no lock then) or when this folder has values already.
    pub fn adopt(&mut self, old_root: &str, key: &CollectionKey, old_is_gone: bool) -> bool {
        let old = map_key(&key.at(old_root));
        let new = map_key(key);
        if !old_is_gone || self.collections.contains_key(&new) {
            return false;
        }
        let Some(contents) = self.collections.remove(&old) else {
            return false;
        };
        let mut values = contents.values;
        // The new files may name any host: a value that was typed and never sent asks, too.
        for record in values.values_mut() {
            record.typed &= !record.origins.is_empty();
        }
        self.collections.insert(
            new,
            Contents {
                values,
                files: BTreeSet::new(),
                allowed: contents.allowed,
            },
        );
        true
    }

    /// Drops what is kept under the folder or environment at `rel`; true if there was any.
    pub fn removed(&mut self, key: &CollectionKey, rel: &RelPath) -> bool {
        let files = self.drop_request_files(key, rel);
        let Some(contents) = self.collections.get_mut(&map_key(key)) else {
            return false;
        };
        let environment = environment_of(rel);
        if let Some(environment) = environment {
            contents
                .allowed
                .retain(|allowed| !allowed.is_of(environment));
        }
        let before = contents.values.len();
        contents.values.retain(|name, _| match name {
            SecretName::FolderVariable { folder, .. } => {
                !RelPath::parse(folder).is_some_and(|path| path.starts_with(rel))
            }
            SecretName::EnvironmentVariable {
                environment: of, ..
            }
            | SecretName::Captured {
                environment: of, ..
            } => environment != Some(of.as_str()),
            _ => true,
        });
        files || contents.values.len() != before
    }

    /// A folder or environment was renamed or moved by TinyToys.
    pub fn moved(&mut self, key: &CollectionKey, from: &RelPath, to: &RelPath) {
        self.drop_request_files(key, from);
        let Some(contents) = self.collections.get_mut(&map_key(key)) else {
            return;
        };
        let name_of = |path: &RelPath| stem(path.name()).to_owned();
        let environment = environment_of(from).is_some();
        if environment {
            contents.allowed = std::mem::take(&mut contents.allowed)
                .into_iter()
                .map(|allowed| allowed.renamed(&name_of(from), &name_of(to)))
                .collect();
        }
        contents.values = std::mem::take(&mut contents.values)
            .into_iter()
            .map(|(mut name, record)| {
                match &mut name {
                    SecretName::FolderVariable { folder, .. } if !environment => {
                        if let Some(new) =
                            RelPath::parse(folder).and_then(|path| path.moved(from, to))
                        {
                            *folder = new.to_string();
                        }
                    }
                    SecretName::EnvironmentVariable {
                        environment: of, ..
                    }
                    | SecretName::Captured {
                        environment: of, ..
                    } if environment && *of == name_of(from) => {
                        *of = name_of(to);
                    }
                    _ => {}
                }
                (name, record)
            })
            .collect();
    }

    /// Settings `Secrets`, `Forget all`: values and tokens go, plain globals stay.
    pub fn forget_secrets(&mut self) {
        let globals = map_key(&CollectionKey::globals());
        for (key, contents) in &mut self.collections {
            let shared = *key == globals;
            contents.values.retain(|name, record| {
                let plain = matches!(name, SecretName::Global(_))
                    || (shared && matches!(name, SecretName::EnvironmentVariable { .. }));
                plain && !record.hidden
            });
        }
    }

    /// Settings `Allowed hosts and files`, `Forget all`.
    pub fn forget_trust(&mut self) {
        for contents in self.collections.values_mut() {
            contents.files.clear();
            contents.allowed.clear();
            for record in contents.values.values_mut() {
                record.origins.clear();
                // Sent before: it is asked for again, not bound silently.
                record.typed = false;
                record.server = None;
            }
        }
    }

    pub(super) fn encode(&self) -> io::Result<Vec<u8>> {
        let collections = self
            .collections
            .iter()
            .map(|((id, root), contents)| Bucket {
                key: CollectionKey::new(id, Path::new(root)),
                values: contents
                    .values
                    .iter()
                    .map(|(name, record)| (name.clone(), record.clone()))
                    .collect(),
                files: contents.files.clone(),
                allowed: contents.allowed.clone(),
            })
            .collect();
        serde_json::to_vec(&Stored {
            version: VERSION,
            collections,
            shared: self.shared.clone(),
        })
        .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    /// `None` for anything this version does not understand.
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let stored: Stored = serde_json::from_slice(bytes).ok()?;
        if stored.version != VERSION {
            return None;
        }
        let collections = stored
            .collections
            .into_iter()
            .map(|bucket| {
                let key = bucket.key.unwrap_or_else(CollectionKey::globals);
                let contents = Contents {
                    values: bucket.values.into_iter().collect(),
                    files: bucket.files,
                    allowed: bucket.allowed,
                };
                (map_key(&key), contents)
            })
            .collect();
        Some(Self {
            collections,
            shared: stored.shared,
        })
    }
}
