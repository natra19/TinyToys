//! Shared environments: usable in every collection and by requests not saved yet. Kept here,
//! beside `Globals`: the list in `secrets.bin`, each value as a record of the `Globals` bucket,
//! so that a secret of one is followed like any other stored secret.

use serde::{Deserialize, Serialize};

use super::{SecretName, Secrets, Source, map_key};
use crate::store::trust::CollectionKey;

/// Begins the id of a shared environment. No file name can hold a `:`, so the values, cookies
/// and captures of a shared environment never meet those of a collection's own.
pub const SHARED_PREFIX: &str = "shared:";

/// Whether an active environment's id is a shared one, not the stem of a file.
pub fn is_shared(environment: &str) -> bool {
    environment.starts_with(SHARED_PREFIX)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedVariable {
    pub name: String,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedEnvironment {
    /// Never used again once deleted.
    pub id: String,
    pub name: String,
    /// In the order they were written.
    #[serde(default)]
    pub variables: Vec<SharedVariable>,
}

impl std::fmt::Debug for SharedEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedEnvironment(..)")
    }
}

fn value_name(environment: &str, name: &str) -> SecretName {
    SecretName::EnvironmentVariable {
        environment: environment.to_owned(),
        name: name.to_owned(),
    }
}

impl Secrets {
    pub fn shared_environments(&self) -> &[SharedEnvironment] {
        &self.shared
    }

    pub fn shared_environment(&self, id: &str) -> Option<&SharedEnvironment> {
        self.shared.iter().find(|shared| shared.id == id)
    }

    /// The value of a variable of a shared environment, and whether it is hidden.
    pub fn shared_value(&self, id: &str, name: &str) -> Option<(&str, bool)> {
        let record = self.record(&CollectionKey::globals(), &value_name(id, name))?;
        Some((record.value.as_str(), record.hidden))
    }

    /// An empty one. `id` begins with [`SHARED_PREFIX`].
    pub fn add_shared(&mut self, id: &str, name: &str) {
        self.shared.push(SharedEnvironment {
            id: id.to_owned(),
            name: name.to_owned(),
            variables: Vec::new(),
        });
    }

    pub fn rename_shared(&mut self, id: &str, name: &str) {
        if let Some(shared) = self.shared.iter_mut().find(|shared| shared.id == id) {
            name.clone_into(&mut shared.name);
        }
    }

    /// Sets one variable, at the end if it is new. An empty secret keeps no value.
    pub fn set_shared_variable(
        &mut self,
        id: &str,
        name: &str,
        value: &str,
        secret: bool,
        source: Source<'_>,
    ) {
        let Some(shared) = self.shared.iter_mut().find(|shared| shared.id == id) else {
            return;
        };
        match shared.variables.iter_mut().find(|v| v.name == name) {
            Some(variable) => variable.secret = secret,
            None => shared.variables.push(SharedVariable {
                name: name.to_owned(),
                secret,
            }),
        }
        let key = CollectionKey::globals();
        if secret && value.is_empty() {
            self.remove(&key, &value_name(id, name));
        } else {
            self.set(&key, value_name(id, name), value, secret, source);
        }
    }

    /// The variables become exactly `names`, in this order; values of the others go.
    pub fn keep_shared_variables(&mut self, id: &str, names: &[&str]) {
        let Some(shared) = self.shared.iter_mut().find(|shared| shared.id == id) else {
            return;
        };
        let mut old = std::mem::take(&mut shared.variables);
        let mut gone = Vec::new();
        for name in names {
            if let Some(at) = old.iter().position(|v| v.name == *name) {
                shared.variables.push(old.remove(at));
            }
        }
        gone.extend(old.into_iter().map(|v| v.name));
        let key = CollectionKey::globals();
        for name in gone {
            self.remove(&key, &value_name(id, &name));
        }
    }

    /// A copy under a new id. No host is allowed for the copied values, and none counts as
    /// typed: each asks before it is first sent.
    pub fn duplicate_shared(&mut self, id: &str, new_id: &str, name: &str) {
        let Some(mut copy) = self.shared_environment(id).cloned() else {
            return;
        };
        new_id.clone_into(&mut copy.id);
        name.clone_into(&mut copy.name);
        let values: Vec<(String, String, bool)> = copy
            .variables
            .iter()
            .filter_map(|v| {
                let (value, hidden) = self.shared_value(id, &v.name)?;
                Some((v.name.clone(), value.to_owned(), hidden))
            })
            .collect();
        self.shared.push(copy);
        for (variable, value, hidden) in values {
            let key = CollectionKey::globals();
            let name = value_name(new_id, &variable);
            self.set(&key, name, &value, hidden, Source::Other);
        }
    }

    /// The environment, its values, and what was captured into it in every collection.
    pub fn remove_shared(&mut self, id: &str) {
        self.shared.retain(|shared| shared.id != id);
        self.drop_environment(id);
    }

    /// What is kept for the shared environment `id`, in every bucket.
    pub fn drop_environment(&mut self, id: &str) {
        if !is_shared(id) {
            return;
        }
        let globals = map_key(&CollectionKey::globals());
        for (key, contents) in &mut self.collections {
            contents.values.retain(|name, _| match name {
                SecretName::Captured { environment, .. } => environment != id,
                SecretName::EnvironmentVariable { environment, .. } => {
                    *key != globals || environment != id
                }
                _ => true,
            });
            contents.allowed.retain(|allowed| !allowed.is_of(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assemble::Origin;
    use crate::store::local::OriginDecision;

    const ID: &str = "shared:1";

    fn host() -> Origin {
        Origin {
            https: true,
            host: "a.test".to_owned(),
            port: 443,
        }
    }

    fn made() -> Secrets {
        let mut secrets = Secrets::default();
        secrets.add_shared(ID, "local");
        secrets.set_shared_variable(ID, "url", "https://a.test", false, Source::Typed);
        secrets.set_shared_variable(ID, "token", "s3cret", true, Source::Typed);
        secrets
    }

    fn names(secrets: &Secrets, id: &str) -> Vec<String> {
        let shared = secrets.shared_environment(id).expect("there");
        shared.variables.iter().map(|v| v.name.clone()).collect()
    }

    #[test]
    fn is_stored_and_read_back_in_the_order_written() {
        let read = Secrets::decode(&made().encode().expect("encodes")).expect("decodes");
        assert_eq!(names(&read, ID), ["url", "token"]);
        assert_eq!(read.shared_value(ID, "token"), Some(("s3cret", true)));
        assert_eq!(
            read.shared_value(ID, "url"),
            Some(("https://a.test", false))
        );
    }

    #[test]
    fn a_file_written_before_shared_environments_loads() {
        let old = br#"{"version":1,"collections":[{"key":null,"values":[],"files":[]}]}"#;
        let secrets = Secrets::decode(old).expect("decodes");
        assert!(secrets.shared_environments().is_empty());
    }

    #[test]
    fn its_secret_asks_like_a_global_one_although_typed_here() {
        let name = value_name(ID, "token");
        let globals = CollectionKey::globals();
        assert_eq!(
            made().decide(&globals, &name, &host()),
            OriginDecision::Ask {
                used_before: Vec::new()
            }
        );
    }

    #[test]
    fn keeping_some_names_drops_the_values_of_the_others() {
        let mut secrets = made();
        secrets.keep_shared_variables(ID, &["url"]);
        assert_eq!(names(&secrets, ID), ["url"]);
        assert_eq!(secrets.shared_value(ID, "token"), None);
    }

    #[test]
    fn forgetting_secrets_keeps_the_plain_values_and_the_list() {
        let mut secrets = made();
        secrets.forget_secrets();
        assert_eq!(names(&secrets, ID), ["url", "token"]);
        assert!(secrets.shared_value(ID, "url").is_some());
        assert_eq!(secrets.shared_value(ID, "token"), None);
    }

    #[test]
    fn deleting_takes_the_values_and_what_was_captured_in_every_collection() {
        let mut secrets = made();
        secrets.duplicate_shared(ID, "shared:2", "copy");
        let other = CollectionKey::new("id", std::path::Path::new("C:/c")).expect("a key");
        let captured = |environment: &str| SecretName::Captured {
            environment: environment.to_owned(),
            name: "t".to_owned(),
        };
        secrets.set(&other, captured(ID), "v", true, Source::Other);
        secrets.set(&other, captured("local"), "v", true, Source::Other);
        secrets.remove_shared(ID);
        assert!(secrets.shared_environment(ID).is_none());
        assert_eq!(secrets.shared_value(ID, "token"), None);
        assert_eq!(secrets.value(&other, &captured(ID)), None);
        assert!(secrets.value(&other, &captured("local")).is_some());
        assert_eq!(
            secrets.shared_value("shared:2", "token"),
            Some(("s3cret", true))
        );
    }
}
