//! What a request can see: the variables by precedence, what it inherits, and the stored
//! secrets of its collection.

use tt_http::store::load::Loaded;
use tt_http::store::local::{SecretName, is_shared};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{FileError, RelPath};
use tt_http::vars::{Origin, Value};

use crate::collections::{Book, cannot_read, stem};
use crate::request::prepare::Scope;
use crate::trust::local::{Kept, own_key};

fn globals(scope: &mut Scope, kept: &Kept) {
    let key = CollectionKey::globals();
    for name in kept.secrets.names(&key) {
        let SecretName::Global(variable) = name else {
            continue;
        };
        let Some(value) = kept.secrets.value(&key, name) else {
            continue;
        };
        let value = if kept.secrets.is_hidden(&key, name) {
            Value::Secret(value.to_owned())
        } else {
            Value::Template(value.to_owned())
        };
        scope.variables.insert(Origin::Globals, variable, value);
    }
}

fn readable<'a, M>(
    scope: &mut Scope,
    file: &'a Result<Loaded<M>, FileError>,
    name: &str,
) -> Option<&'a M> {
    match file {
        Ok(loaded) => Some(&loaded.model),
        // what it would have added is unknown: nothing is sent without it
        Err(error) => {
            scope.broken.get_or_insert_with(|| cannot_read(name, error));
            None
        }
    }
}

/// Captured values go first; those kept in memory shadow those on disk.
fn captured(scope: &mut Scope, key: &CollectionKey, environment: &str, kept: &Kept) {
    for store in [&kept.session, &kept.secrets] {
        for name in store.names(key) {
            let SecretName::Captured {
                environment: of,
                name: variable,
            } = name
            else {
                continue;
            };
            let (true, Some(value)) = (of == environment, store.value(key, name)) else {
                continue;
            };
            // a server's answer is never read as a template
            let value = if store.is_hidden(key, name) {
                Value::Secret(value.to_owned())
            } else if store.goes_anywhere(key, name) {
                Value::Literal(value.to_owned())
            } else {
                Value::Tracked(value.to_owned())
            };
            scope.variables.insert(Origin::Captured, variable, value);
        }
    }
}

/// The values of the shared environment `id`, if it is still there.
fn shared(scope: &mut Scope, kept: &Kept, id: &str) {
    let Some(environment) = kept.secrets.shared_environment(id) else {
        return;
    };
    scope.names.insert(id.to_owned(), environment.name.clone());
    let origin = Origin::Environment(id.to_owned());
    for variable in &environment.variables {
        let value = match kept.secrets.shared_value(id, &variable.name) {
            Some((value, hidden)) if hidden || variable.secret => Value::Secret(value.to_owned()),
            Some((value, _)) => Value::Template(value.to_owned()),
            None if variable.secret => Value::Unavailable,
            None => Value::Template(String::new()),
        };
        scope
            .variables
            .insert(origin.clone(), &variable.name, value);
    }
    id.clone_into(&mut scope.environment);
}

/// `path` is the request's file; `None` for one that has none yet.
pub(crate) fn scope(book: Option<&Book>, path: Option<&RelPath>, kept: &Kept) -> Scope {
    let mut scope = Scope::default();
    globals(&mut scope, kept);
    let Some(book) = book else {
        if let Some(id) = &kept.state.unsaved_environment {
            shared(&mut scope, kept, id);
        }
        let environment = scope.environment.clone();
        captured(&mut scope, &CollectionKey::globals(), &environment, kept);
        return scope;
    };
    let key = book.key();
    let secret = |name: SecretName| {
        let key = key.as_ref()?;
        kept.secrets.value(key, &name).map(str::to_owned)
    };
    scope.root = Some(book.root().to_owned());
    scope.key.clone_from(&key);
    scope.own = own_key(key.clone(), book.root());

    if let Some(id) = book.environment.as_deref().filter(|id| is_shared(id)) {
        shared(&mut scope, kept, id);
    } else if let Some(environment) = book.environment_node() {
        let id = stem(environment.path.name()).to_owned();
        scope.names.insert(id.clone(), environment.name.clone());
        if let Some(model) = readable(&mut scope, &environment.file, environment.path.name()) {
            let origin = Origin::Environment(id.clone());
            scope.variables.add(&origin, &model.variables, |name| {
                secret(SecretName::EnvironmentVariable {
                    environment: id.clone(),
                    name: name.to_owned(),
                })
            });
        }
        scope.environment = id;
    }
    let holder = scope.own.clone().unwrap_or_else(CollectionKey::globals);
    let environment = scope.environment.clone();
    captured(&mut scope, &holder, &environment, kept);

    let folders = path.map(|path| book.folders_of(path)).unwrap_or_default();
    // nearest first: that is the precedence among folders
    for folder in folders.iter().rev() {
        let rel = folder.path.to_string();
        scope.names.insert(rel.clone(), folder.name.clone());
        let Some(file) = &folder.file else { continue };
        if let Some(model) = readable(&mut scope, file, "folder.toml") {
            let origin = Origin::Folder(rel.clone());
            scope.variables.add(&origin, &model.variables, |name| {
                secret(SecretName::FolderVariable {
                    folder: rel.clone(),
                    name: name.to_owned(),
                })
            });
        }
    }
    scope.folders = folders
        .iter()
        .filter_map(|folder| folder.file.as_ref()?.as_ref().ok())
        .map(|loaded| loaded.model.clone())
        .collect();

    if let Some(model) = readable(&mut scope, &book.tree.file, "collection.toml") {
        let origin = Origin::Collection(model.name.clone());
        scope.variables.add(&origin, &model.variables, |name| {
            secret(SecretName::CollectionVariable(name.to_owned()))
        });
        scope.collection = Some(model.clone());
    }

    if let Some(key) = &key {
        for name in kept.secrets.names(key) {
            if let SecretName::Auth(reference) = name
                && let Some(value) = kept.secrets.value(key, name)
            {
                scope.stored.insert(reference.clone(), value.to_owned());
            }
        }
    }
    scope
}
