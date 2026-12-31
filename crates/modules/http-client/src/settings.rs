//! The settings of a collection or of a folder while they are edited: name, auth, headers and
//! variables. Holds secrets: never print it.

use std::io;
use std::path::{Path, PathBuf};

use tt_http::model::{Auth, Collection, FORMAT, Folder, Row, SecretValue, Variable};
use tt_http::store::local::{LocalStore, Secrets};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Expected, RelPath, StoreError, files};
use tt_win::atomic_file::{self, Existing};

use crate::adapters::Dpapi;
use crate::collections::save::{Move, keep_secrets, secret_fields};
use crate::environments::editor::{Editor, Which};
use crate::request::edit::AuthSpare;
use crate::trust::local::Shared;

/// What the editor changes of `collection.toml` or `folder.toml`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Meta {
    pub(crate) name: String,
    pub(crate) auth: Auth,
    pub(crate) headers: Vec<Row>,
    pub(crate) variables: Vec<Variable>,
}

impl From<&Collection> for Meta {
    fn from(model: &Collection) -> Self {
        Self {
            name: model.name.clone(),
            auth: model.auth.clone(),
            headers: model.headers.clone(),
            variables: model.variables.clone(),
        }
    }
}

impl From<&Folder> for Meta {
    fn from(model: &Folder) -> Self {
        Self {
            name: model.name.clone(),
            auth: model.auth.clone(),
            headers: model.headers.clone(),
            variables: model.variables.clone(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Settings {
    pub(crate) root: PathBuf,
    /// The root path for the collection itself.
    pub(crate) folder: RelPath,
    pub(crate) name: String,
    pub(crate) auth: Auth,
    /// What the other auth kinds held.
    pub(crate) auth_spare: AuthSpare,
    pub(crate) headers: Vec<Row>,
    pub(crate) variables: Editor,
    /// The file as read: what the edits and an outside change are measured against.
    pub(crate) base: Meta,
    /// The secret of the auth was typed in this window.
    pub(crate) typed: bool,
    pub(crate) revealed: bool,
}

impl Settings {
    pub(crate) fn new(
        root: PathBuf,
        folder: RelPath,
        meta: Meta,
        key: Option<&CollectionKey>,
        secrets: &Secrets,
    ) -> Self {
        let variables = Editor::of_variables(
            root.clone(),
            Which::Folder(folder.clone()),
            meta.name.clone(),
            &meta.variables,
            key,
            secrets,
        );
        Self {
            root,
            folder,
            name: meta.name.clone(),
            auth: meta.auth.clone(),
            auth_spare: AuthSpare::default(),
            headers: meta.headers.clone(),
            variables,
            base: meta,
            typed: false,
            revealed: false,
        }
    }

    pub(crate) fn unsaved(&self) -> bool {
        self.name != self.base.name
            || self.auth != self.base.auth
            || self.headers != self.base.headers
            || self.variables.unsaved
    }

    /// The reference of a stored secret of the auth.
    pub(crate) fn reference(&self) -> Option<&str> {
        crate::request::edit::stored_reference(&self.auth)
    }

    fn file(&self) -> Option<RelPath> {
        if self.folder.is_root() {
            RelPath::parse("collection.toml")
        } else {
            self.folder.join("folder.toml")
        }
    }

    fn wanted(&self) -> Meta {
        let mut headers = self.headers.clone();
        headers.retain(|row| !row.name.trim().is_empty());
        Meta {
            name: self.name.trim().to_owned(),
            auth: self.auth.clone(),
            headers,
            variables: self.variables.model().variables,
        }
    }

    /// Takes literal secrets out of the auth and stores every secret value. Before the file.
    fn keep(
        &self,
        meta: &mut Meta,
        key: Option<&CollectionKey>,
        store: &LocalStore<Dpapi>,
        shared: &Shared,
    ) -> Result<(), StoreError> {
        let mut held = shared.lock();
        let mut secrets = held.secrets.clone();
        let mut request = crate::request::empty_request();
        request.auth = meta.auth.clone();
        let at = Move {
            from: key,
            to: key,
            typed: self.typed,
        };
        if !keep_secrets(&mut request, Some(&self.base.auth), &mut secrets, &at) {
            return Err(StoreError::NotAllowed);
        }
        meta.auth = request.auth;
        match key {
            Some(key) => self.variables.keep(&mut secrets, key),
            None if (self.variables.rows.iter()).any(|r| r.secret && !r.value.is_empty()) => {
                return Err(StoreError::NotAllowed);
            }
            None => {}
        }
        store
            .save_secrets(&secrets)
            .map_err(StoreError::LocalData)?;
        held.secrets = secrets;
        Ok(())
    }
}

/// Writes the settings. The new name stays for the rename that follows, which moves the folder
/// with it. A file that changed since it was read is left alone unless `overwrite`.
pub(crate) fn write(
    dir: &CollectionDir,
    settings: &Settings,
    overwrite: bool,
    key: Option<&CollectionKey>,
    store: &LocalStore<Dpapi>,
    shared: &Shared,
) -> Result<Meta, StoreError> {
    let file = settings.file().ok_or(StoreError::NotAllowed)?;
    let mut meta = settings.wanted();
    macro_rules! put {
        ($model:ty, $new:expr) => {{
            let read = match dir.read::<$model>(&file) {
                Ok(read) => Some(read),
                // a folder without its file yet
                Err(StoreError::Removed) if !settings.folder.is_root() => None,
                Err(error) => return Err(error),
            };
            if !overwrite
                && let Some(read) = &read
                && Meta::from(&read.model) != settings.base
            {
                return Err(StoreError::Changed {
                    current: read.stamp,
                });
            }
            settings.keep(&mut meta, key, store, shared)?;
            let stamp = read.as_ref().map(|r| r.stamp);
            let mut model = match read {
                Some(read) => read.model,
                None => $new,
            };
            if stamp.is_none() {
                model.name = meta.name.clone();
            } else {
                meta.name = model.name.clone();
            }
            model.auth = meta.auth.clone();
            model.headers = meta.headers.clone();
            model.variables = meta.variables.clone();
            match stamp {
                Some(stamp) => dir.save(&file, &model, Expected::Unchanged(stamp))?,
                None => dir.save_again(&file, &model)?,
            };
        }};
    }
    if settings.folder.is_root() {
        put!(Collection, return Err(StoreError::Removed));
    } else {
        put!(
            Folder,
            Folder {
                format: FORMAT,
                name: meta.name.clone(),
                order: Vec::new(),
                auth: Auth::Inherit,
                headers: Vec::new(),
                variables: Vec::new(),
            }
        );
    }
    Ok(meta)
}

/// The tool stops with edits that could not be written over an outside change: they go beside
/// the file, under a name the tree does not read.
pub(crate) fn write_beside(dir: &CollectionDir, settings: &Settings, mut meta: Meta) {
    for field in secret_fields(&mut meta.auth) {
        if matches!(field, SecretValue::Template(text) if !text.contains("{{")) {
            *field = SecretValue::Template(String::new());
        }
    }
    let Some(file) = settings.file() else { return };
    let mut path = dir.root().to_owned();
    path.extend(file.parts());
    let folder = Folder {
        format: FORMAT,
        name: meta.name,
        order: Vec::new(),
        auth: meta.auth,
        headers: meta.headers,
        variables: meta.variables,
    };
    let written = files::render_new(&folder)
        .map_err(|_| ())
        .and_then(|bytes| write_free(&path, &bytes).map_err(|_| ()));
    if written.is_err() {
        tracing::warn!("unsaved settings changes were not kept");
    }
}

/// `<file>.toml.unsaved`, or the next name of that kind that is free. What is there stays, and
/// a link under one of the names is not followed.
pub(crate) fn write_free(file: &Path, bytes: &[u8]) -> io::Result<()> {
    for number in 1..100 {
        let extension = if number == 1 {
            "toml.unsaved".to_owned()
        } else {
            format!("toml.{number}.unsaved")
        };
        match atomic_file::write(&file.with_extension(extension), bytes, Existing::Keep) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            done => return done,
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
