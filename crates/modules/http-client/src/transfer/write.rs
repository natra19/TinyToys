//! Makes what was imported. Only new files and folders are written, each is noted, and unless
//! the whole import succeeds they are removed again. Secrets go to the local store, last.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tt_http::import::{Bundle, FolderItem, Item, Secret};
use tt_http::model::{Collection, Environment, Folder};
use tt_http::store::files::{FileModel, render_new};
use tt_http::store::local::{LocalData, LocalStore, PathData, SecretName, Source};
use tt_http::store::names::{free_name, slug};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Expected, MoveNew, RelPath};

use super::Stop;
use super::names::Names;
use crate::adapters::Dpapi;
use crate::trust::local::Shared;

/// Where secrets are kept.
#[derive(Clone)]
pub(crate) struct Vault {
    pub(crate) store: Arc<LocalStore<Dpapi>>,
    pub(crate) shared: Shared,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) requests: usize,
    pub(crate) folders: usize,
    pub(crate) environments: usize,
}

#[derive(Debug)]
pub(crate) struct Written {
    pub(crate) root: PathBuf,
    /// The collection's name.
    pub(crate) name: String,
    pub(crate) counts: Counts,
    /// What a name already taken led to.
    pub(crate) notes: Vec<String>,
}

/// Called before each file and before the secrets; an error stops the import.
pub(crate) type Step<'a> = dyn FnMut() -> Result<(), Stop> + 'a;

/// What the store reads of one collection.
const MAX_ENVIRONMENTS: usize = 200;
const UNWRITTEN: &str = "a file couldn't be written";

/// What this import has made. Dropped without [`Made::keep`], it takes all of it away again,
/// also when the import panics.
#[derive(Default)]
struct Made {
    /// In the order made; the flag says it is a folder.
    paths: Vec<(PathBuf, bool)>,
}

impl Made {
    fn keep(mut self) {
        self.paths.clear();
    }

    /// A new folder; one that is there is an error and is not noted.
    fn folder(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)?;
        self.paths.push((path.to_owned(), true));
        Ok(())
    }

    /// A new file; never over an existing one.
    fn file(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        self.paths.push((path.to_owned(), false));
        file.write_all(bytes)?;
        file.sync_all()
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for (path, folder) in self.paths.drain(..).rev() {
            // a folder that something else was put into stays
            let removed = if folder {
                fs::remove_dir(&path)
            } else {
                fs::remove_file(&path)
            };
            if let Err(error) = removed {
                tracing::warn!(kind = %error.kind(), "not removed after a failed import");
            }
        }
    }
}

struct Writer<'a, 'b> {
    made: Made,
    step: &'a mut Step<'b>,
    secrets: Vec<(SecretName, String)>,
    counts: Counts,
}

impl Writer<'_, '_> {
    fn model<M: FileModel>(&mut self, path: &Path, model: &M) -> Result<(), Stop> {
        (self.step)()?;
        let bytes = render_new(model).map_err(|_| Stop::because(UNWRITTEN))?;
        self.made
            .file(path, &bytes)
            .map_err(|_| Stop::because(UNWRITTEN))
    }

    fn hold(&mut self, values: &[Secret], name: impl Fn(&str) -> SecretName) {
        for secret in values {
            self.secrets
                .push((name(&secret.name), secret.value.clone()));
        }
    }

    /// The files and folders of one level, in the order of the bundle. Gives their names for
    /// the level's `order`.
    fn items(&mut self, dir: &Path, rel: &RelPath, items: &[Item]) -> Result<Vec<String>, Stop> {
        let mut order = Vec::new();
        let mut taken = HashSet::new();
        for item in items {
            let (stem, extension) = match item {
                Item::Request(request) => (slug(&request.name, "request"), ".toml"),
                Item::Folder(folder) => (slug(&folder.folder.name, "folder"), ""),
            };
            let name = free_name(&stem, extension, |name| {
                taken.contains(&name.to_lowercase())
            })
            .ok_or_else(|| Stop::because(UNWRITTEN))?;
            taken.insert(name.to_lowercase());
            let path = dir.join(&name);
            match item {
                Item::Request(request) => {
                    self.model(&path, request.as_ref())?;
                    self.counts.requests += 1;
                }
                Item::Folder(folder) => {
                    let rel = rel.join(&name).ok_or_else(|| Stop::because(UNWRITTEN))?;
                    self.folder(&path, &rel, folder)?;
                }
            }
            order.push(name);
        }
        Ok(order)
    }

    fn folder(&mut self, path: &Path, rel: &RelPath, item: &FolderItem) -> Result<(), Stop> {
        (self.step)()?;
        self.made
            .folder(path)
            .map_err(|_| Stop::because(UNWRITTEN))?;
        let meta = Folder {
            order: self.items(path, rel, &item.items)?,
            ..item.folder.clone()
        };
        self.model(&path.join("folder.toml"), &meta)?;
        let folder = rel.to_string();
        self.hold(&item.secrets, |name| SecretName::FolderVariable {
            folder: folder.clone(),
            name: name.to_owned(),
        });
        self.counts.folders += 1;
        Ok(())
    }

    /// The values go to the store, or nothing is changed.
    fn keep_secrets(&mut self, vault: &Vault, key: Option<&CollectionKey>) -> Result<(), Stop> {
        (self.step)()?;
        if self.secrets.is_empty() {
            return Ok(());
        }
        let Some(key) = key else {
            return Err(Stop::because(
                "this collection has no id, so secrets can't be kept for it",
            ));
        };
        let mut kept = vault.shared.lock();
        let mut secrets = kept.secrets.clone();
        for (name, value) in self.secrets.drain(..) {
            secrets.set(key, name, &value, true, Source::Other);
        }
        vault
            .store
            .save_secrets(&secrets)
            .map_err(|_| Stop::because("the secrets couldn't be stored on this PC"))?;
        kept.secrets = secrets;
        Ok(())
    }
}

/// A new collection in a new folder of `parent`, which is made if it is not there.
pub(crate) fn new_collection(
    parent: &Path,
    bundle: &Bundle,
    random: [u8; 16],
    move_new: MoveNew,
    vault: &Vault,
    step: &mut Step<'_>,
) -> Result<Written, Stop> {
    step()?;
    let mut name = bundle.collection.name.trim().to_owned();
    if name.is_empty() {
        "Imported".clone_into(&mut name);
    }
    // taken away last, if this import had to make them and nothing else is in them
    let missing: Vec<PathBuf> = parent
        .ancestors()
        .take_while(|folder| !folder.as_os_str().is_empty() && !folder.exists())
        .map(Path::to_owned)
        .collect();
    let mut writer = Writer {
        made: Made::default(),
        step,
        secrets: Vec::new(),
        counts: Counts::default(),
    };
    for folder in missing.iter().rev() {
        writer
            .made
            .folder(folder)
            .map_err(|_| Stop::because("the folder couldn't be made"))?;
    }
    let dir = CollectionDir::create(parent, &name, random, move_new)
        .map_err(|_| Stop::because("the folder couldn't be made"))?;
    let root = dir.root().to_owned();
    writer.made.paths.push((root.clone(), true));
    let file = root.join("collection.toml");
    writer.made.paths.push((file, false));
    let mut notes = Vec::new();
    let folder_name = root.file_name().unwrap_or_default().to_string_lossy();
    let stem = slug(&name, "collection");
    if folder_name != stem {
        notes.push(format!(
            "A folder named {stem} was already there and was not touched; this one is \
             {folder_name}."
        ));
    }

    let order = writer.items(&root, &RelPath::root(), &bundle.items)?;
    let mut names = Names::default();
    if !bundle.environments.is_empty() {
        let folder = root.join("environments");
        writer
            .made
            .folder(&folder)
            .map_err(|_| Stop::because(UNWRITTEN))?;
        for item in &bundle.environments {
            let environment = names.take(&item.environment)?;
            let file = format!("{}.toml", slug(&environment.name, "environment"));
            writer.model(&folder.join(&file), &environment)?;
            let environment = file.trim_end_matches(".toml").to_owned();
            writer.hold(&item.secrets, |name| SecretName::EnvironmentVariable {
                environment: environment.clone(),
                name: name.to_owned(),
            });
            writer.counts.environments += 1;
        }
    }

    // the collection file, now with its order; its id is the one made with the folder
    (writer.step)()?;
    let rel = RelPath::parse("collection.toml").ok_or_else(|| Stop::because(UNWRITTEN))?;
    let loaded = dir
        .read::<Collection>(&rel)
        .map_err(|_| Stop::because(UNWRITTEN))?;
    let model = Collection {
        id: loaded.model.id.clone(),
        name: name.clone(),
        order,
        ..bundle.collection.clone()
    };
    dir.save(&rel, &model, Expected::Unchanged(loaded.stamp))
        .map_err(|_| Stop::because(UNWRITTEN))?;

    writer.hold(&bundle.secrets, |name| {
        SecretName::CollectionVariable(name.to_owned())
    });
    writer.hold(&bundle.auth_secrets, |name| {
        SecretName::Auth(name.to_owned())
    });
    let key = CollectionKey::new(&model.id, &root);
    writer.keep_secrets(vault, key.as_ref())?;
    notes.extend(names.note());
    let counts = writer.counts;
    writer.made.keep();
    Ok(Written {
        root,
        name,
        counts,
        notes,
    })
}

/// The environments of a bundle that holds nothing else, added to an open collection. An
/// environment that is there is never written over.
pub(crate) fn into_collection(
    dir: &CollectionDir,
    key: Option<&CollectionKey>,
    name: &str,
    bundle: &Bundle,
    vault: &Vault,
    step: &mut Step<'_>,
) -> Result<Written, Stop> {
    step()?;
    let mut writer = Writer {
        made: Made::default(),
        step,
        secrets: Vec::new(),
        counts: Counts::default(),
    };
    let existing = dir.load().environments;
    let mut names = Names::of(&existing);
    let room = MAX_ENVIRONMENTS.saturating_sub(existing.len());
    let folder = dir.root().join("environments");
    let new_folder = !folder.exists();
    for item in bundle.environments.iter().take(room) {
        (writer.step)()?;
        let model = names.take(&item.environment)?;
        let created = {
            let mut kept = vault.shared.lock();
            let kept = &mut *kept;
            let mut data = LocalData {
                store: &vault.store,
                key,
                secrets: &mut kept.secrets,
                state: &mut kept.state,
            };
            create_environment(dir, &model, &mut data)
        };
        if new_folder && folder.is_dir() && !writer.made.paths.iter().any(|p| p.0 == folder) {
            writer.made.paths.push((folder.clone(), true));
        }
        let path = created.ok_or_else(|| Stop::because(UNWRITTEN))?;
        writer.made.paths.push((folder.join(path.name()), false));
        let environment = path.name().trim_end_matches(".toml").to_owned();
        writer.hold(&item.secrets, |name| SecretName::EnvironmentVariable {
            environment: environment.clone(),
            name: name.to_owned(),
        });
        writer.counts.environments += 1;
    }
    writer.keep_secrets(vault, key)?;
    let mut notes: Vec<String> = names.note().into_iter().collect();
    match bundle.environments.len().saturating_sub(room) {
        0 => {}
        left => notes.push(format!(
            "A collection holds at most {MAX_ENVIRONMENTS} environments; {left} not added."
        )),
    }
    let counts = writer.counts;
    writer.made.keep();
    Ok(Written {
        root: dir.root().to_owned(),
        name: name.to_owned(),
        counts,
        notes,
    })
}

fn create_environment(
    dir: &CollectionDir,
    environment: &Environment,
    data: &mut dyn PathData,
) -> Option<RelPath> {
    dir.create_environment(environment, data)
        .ok()
        .map(|created| created.path)
}
