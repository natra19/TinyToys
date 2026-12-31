//! A collection as Postman or `.http` files: what would be written and left out, then the
//! writing. A file that is there is replaced only through the save dialog's question or ours.

use std::fs;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use tempfile::NamedTempFile;
use tt_http::export::{self, Export, ExportFile, Options, from_tree};
use tt_http::store::local::{Secrets, State};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Node};

use super::report::capped;
use crate::window::desktop::SaveTo;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Format {
    #[default]
    Postman,
    Http,
}

impl Format {
    /// The name the save dialog starts with.
    pub(crate) fn file_name(self, collection: &str) -> String {
        let stem = tt_http::store::names::slug(collection, "collection");
        match self {
            Self::Postman => format!("{stem}.postman_collection.json"),
            Self::Http => format!("{stem}.http"),
        }
    }
}

/// Names of the requests with settings kept on this PC.
fn local_settings(nodes: &[Node], key: &CollectionKey, state: &State, names: &mut Vec<String>) {
    for node in nodes {
        match node {
            Node::Request(request) => {
                let kept = state
                    .request_local(key, &request.path)
                    .is_some_and(|local| {
                        local.proxy.is_some()
                            || !local.certificate_off.is_empty()
                            || !local.client_certificates.is_empty()
                    });
                if kept {
                    names.push(request.name.clone());
                }
            }
            Node::Folder(folder) => local_settings(&folder.children, key, state, names),
        }
    }
}

/// What the export would be. `secrets` and `state` are copies of what is kept on this PC.
pub(crate) fn preview(
    dir: &CollectionDir,
    secrets: &Secrets,
    state: &State,
    format: Format,
    include_secrets: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Export, String> {
    const UNREADABLE: &str = "Couldn't export: collection.toml can't be read.";
    catch_unwind(AssertUnwindSafe(|| {
        let tree = dir.load();
        let id = tree
            .file
            .as_ref()
            .map(|file| file.model.id.clone())
            .map_err(|_| UNREADABLE.to_owned())?;
        // one without an id has nothing kept
        let key = CollectionKey::new(&id, dir.root())
            .or_else(|| CollectionKey::new("\u{1}no-id", dir.root()))
            .ok_or_else(|| UNREADABLE.to_owned())?;
        let bundle = from_tree(&tree, secrets, &key).ok_or_else(|| UNREADABLE.to_owned())?;
        let mut names = Vec::new();
        local_settings(&tree.children, &key, state, &mut names);
        let options = Options {
            include_secrets,
            local_settings: &names,
        };
        match format {
            Format::Postman => export::postman::try_export(&bundle, options, cancelled),
            Format::Http => export::http_file::try_export(&bundle, options, cancelled),
        }
        .map_err(|error| format!("Couldn't export: {error}."))
    }))
    .unwrap_or_else(|_| Err("Couldn't export this collection.".to_owned()))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Done {
    /// Files beside the chosen one that are there already: ask before they are replaced.
    Ask(Vec<String>),
    Written(usize),
}

/// A plain file name, so that it stays beside the chosen file.
fn beside(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failed {
    pub(crate) message: String,
    /// Files were replaced or created before the failure.
    pub(crate) changed: bool,
}

impl Failed {
    fn untouched(message: String) -> Self {
        Self {
            message,
            changed: false,
        }
    }
}

fn unsaved(name: &str) -> String {
    format!("Couldn't save {name}. Files that were there are unchanged.")
}

/// A file written in full beside where it goes; removed unless it is moved there.
pub(crate) fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

/// Writes the first file where the save dialog said, the others beside it. `replace` names
/// what the user agreed to replace.
pub(crate) fn write(
    target: &dyn SaveTo,
    files: &[ExportFile],
    replace: &[String],
) -> Result<Done, Failed> {
    write_with(target, files, replace, &stage)
}

/// Every file beside the chosen one is written in full first; only then is anything moved
/// into place, the chosen file first.
pub(crate) fn write_with(
    target: &dyn SaveTo,
    files: &[ExportFile],
    replace: &[String],
    stage: &dyn Fn(&Path, &[u8]) -> io::Result<NamedTempFile>,
) -> Result<Done, Failed> {
    let Some((first, others)) = files.split_first() else {
        return Ok(Done::Written(0));
    };
    let chosen = target.path().to_owned();
    let folder = chosen.parent().unwrap_or(Path::new("")).to_owned();
    let chosen_name = chosen
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut there = Vec::new();
    for file in others {
        if !beside(&file.name) || file.name.to_lowercase() == chosen_name.to_lowercase() {
            return Err(Failed::untouched(format!(
                "Choose another name: {} is also written beside it.",
                crate::trust::text::name(&file.name)
            )));
        }
        if fs::symlink_metadata(folder.join(&file.name)).is_ok() {
            there.push(file.name.clone());
        }
    }
    if there.iter().any(|name| !replace.contains(name)) {
        return Ok(Done::Ask(there));
    }
    let mut staged = Vec::new();
    for file in others {
        let written = stage(&folder.join(&file.name), &file.bytes)
            .map_err(|_| Failed::untouched(unsaved(&file.name)))?;
        staged.push((file.name.as_str(), written));
    }
    let (mut replaced, mut created) = (Vec::new(), Vec::new());
    if fs::symlink_metadata(&chosen).is_ok() {
        replaced.push(chosen_name.clone());
    } else {
        created.push(chosen_name.clone());
    }
    target
        .write(&first.bytes)
        .map_err(|_| Failed::untouched(unsaved(&chosen_name)))?;
    for (name, file) in staged {
        let to = folder.join(name);
        let existed = there.iter().any(|there| there == name);
        let moved = if replace.iter().any(|replace| replace == name) {
            file.persist(&to)
        } else {
            file.persist_noclobber(&to)
        };
        if moved.is_err() {
            return Err(half_done(name, &replaced, &created));
        }
        if existed {
            replaced.push(name.to_owned());
        } else {
            created.push(name.to_owned());
        }
    }
    Ok(Done::Written(files.len()))
}

/// Says which files are not what they were, when a later one could not be moved into place.
fn half_done(name: &str, replaced: &[String], created: &[String]) -> Failed {
    let mut message = format!("Couldn't save {name}.");
    for (what, names) in [("replaced", replaced), ("created", created)] {
        if !names.is_empty() {
            let names = names.iter().map(|n| crate::trust::text::name(n)).collect();
            message.push_str(&format!(" Already {what}: {}.", capped(names)));
        }
    }
    Failed {
        message,
        changed: true,
    }
}
