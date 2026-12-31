//! An open collection with the secrets of this PC, as what the exports take.

use crate::import::{Bundle, EnvironmentItem, FolderItem, Item, Secret};
use crate::model::{Auth, SecretValue, Variable, VariableValue};
use crate::store::Tree;
use crate::store::load::{Node, stem};
use crate::store::local::{SecretName, Secrets};
use crate::store::trust::CollectionKey;

struct Source<'a> {
    secrets: &'a Secrets,
    key: &'a CollectionKey,
    auth: Vec<Secret>,
    bundle_report: crate::import::Report,
}

impl Source<'_> {
    fn values(&self, variables: &[Variable], name: impl Fn(&str) -> SecretName) -> Vec<Secret> {
        variables
            .iter()
            .filter(|v| v.value == VariableValue::Secret)
            .filter_map(|v| {
                let value = self.secrets.value(self.key, &name(&v.name))?;
                Some(Secret {
                    name: v.name.clone(),
                    value: value.to_owned(),
                })
            })
            .collect()
    }

    fn auth(&mut self, auth: &Auth) {
        let fields: Vec<&SecretValue> = match auth {
            Auth::Inherit | Auth::None | Auth::ClientCert => Vec::new(),
            Auth::Basic { password, .. } | Auth::Digest { password, .. } => vec![password],
            Auth::Bearer { token } => vec![token],
            Auth::ApiKey { value, .. } => vec![value],
            Auth::OAuth2(oauth) => vec![&oauth.client_secret],
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                ..
            } => vec![access_key, secret_key, session_token],
        };
        for field in fields {
            if let SecretValue::Stored(name) = field
                && let Some(value) = self
                    .secrets
                    .value(self.key, &SecretName::Auth(name.clone()))
            {
                self.auth.push(Secret {
                    name: name.clone(),
                    value: value.to_owned(),
                });
            }
        }
    }

    fn items(&mut self, nodes: &[Node]) -> Vec<Item> {
        let mut items = Vec::new();
        for node in nodes {
            match node {
                Node::Request(request) => match &request.file {
                    Ok(loaded) => {
                        self.auth(&loaded.model.auth);
                        items.push(Item::Request(Box::new(loaded.model.clone())));
                    }
                    Err(_) => self
                        .bundle_report
                        .add(&request.name, "a file that can't be read"),
                },
                Node::Folder(folder) => {
                    let inner = self.items(&folder.children);
                    let mut item: FolderItem = crate::import::folder(&folder.name, inner);
                    match &folder.file {
                        Some(Ok(loaded)) => item.folder = loaded.model.clone(),
                        Some(Err(_)) => self
                            .bundle_report
                            .add(&folder.name, "folder settings that can't be read"),
                        None => {}
                    }
                    self.auth(&item.folder.auth);
                    let path = folder.path.to_string();
                    item.secrets =
                        self.values(&item.folder.variables, |name| SecretName::FolderVariable {
                            folder: path.clone(),
                            name: name.to_owned(),
                        });
                    items.push(Item::Folder(Box::new(item)));
                }
            }
        }
        items
    }
}

/// `None` if `collection.toml` can't be read. Files that can't be read are in the report.
pub fn from_tree(tree: &Tree, secrets: &Secrets, key: &CollectionKey) -> Option<Bundle> {
    let collection = tree.file.as_ref().ok()?.model.clone();
    let mut source = Source {
        secrets,
        key,
        auth: Vec::new(),
        bundle_report: crate::import::Report::default(),
    };
    let collection_name = collection.name.clone();
    let mut bundle = Bundle::new(&collection_name);
    source.auth(&collection.auth);
    bundle.secrets = source.values(&collection.variables, |name| {
        SecretName::CollectionVariable(name.to_owned())
    });
    bundle.collection = collection;
    bundle.items = source.items(&tree.children);
    for environment in &tree.environments {
        let Ok(loaded) = &environment.file else {
            source
                .bundle_report
                .add(&environment.name, "a file that can't be read");
            continue;
        };
        let file = stem(environment.path.name()).to_owned();
        let secrets = source.values(&loaded.model.variables, |name| {
            SecretName::EnvironmentVariable {
                environment: file.clone(),
                name: name.to_owned(),
            }
        });
        bundle.environments.push(EnvironmentItem {
            environment: loaded.model.clone(),
            secrets,
        });
    }
    if tree.truncated {
        source.bundle_report.add(
            &collection_name,
            "what is too deep, too large or too many to read",
        );
    }
    if tree.links_outside + tree.links_inside > 0 {
        source.bundle_report.add(&collection_name, "links");
    }
    bundle.auth_secrets = source.auth;
    bundle.report = source.bundle_report;
    Some(bundle)
}
