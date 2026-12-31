//! The pins of Start turned into items, and the first-run import. Everything here blocks:
//! call it on a worker. Logs hold counts and error codes only.

use std::path::{Path, PathBuf};

use tt_core::quick_access::{Board, Editor, Item, Pin, Target, expand_path, shorten_path, text};
use tt_win::shell_items::ShellTarget;

use crate::desktop::Shell;
use crate::store::Store;

#[cfg(test)]
mod tests;

/// Gives each pin the name Windows shows for it. A pin whose target is gone or has no name is
/// left out. `name` answers for a target, `variable` for a `%VAR%` of a shortcut's path and
/// `folder` for the known folders a stored path may be shortened to.
pub(crate) fn items(
    pins: Vec<Pin>,
    name: impl Fn(&ShellTarget) -> Option<String>,
    variable: impl Fn(&str) -> Option<String>,
    folder: impl Fn(&str) -> Option<String>,
) -> Vec<Item> {
    pins.into_iter()
        .filter_map(|pin| match pin {
            Pin::App(id) => {
                let found = name(&ShellTarget::App(id.clone()))?;
                Some(Item::new(Target::App(id), Some(found)))
            }
            Pin::Link(stored) => {
                let path = expand_path(&stored, &variable)?;
                let found = name(&ShellTarget::File(PathBuf::from(&path)))?;
                let path = shorten_path(&path, &folder);
                Some(Item::new(Target::File(path), Some(found)))
            }
        })
        .collect()
}

/// Writes the first layout from Start's pins when there is none. A failed or empty export
/// writes an empty layout, so that it is not tried again by itself. Returns a notice to
/// raise.
pub(crate) fn first_run(folder: &Path, shell: &dyn Shell) -> Option<&'static str> {
    let (mut store, loaded) = Store::open(folder);
    if !loaded.first_run || loaded.read_only.is_some() {
        return loaded.notice;
    }
    let pins = shell.start_pins().unwrap_or_default();
    let mut editor = Editor::new(Board::default());
    let count = editor.import(pins);
    tracing::info!(count, "first layout made from Start");
    if let Err(error) = store.save(editor.board()) {
        tracing::warn!(%error, "the layout was not saved");
        return Some(text::SAVE_FAILED);
    }
    loaded.notice
}
