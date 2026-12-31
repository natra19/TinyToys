//! The recent colours and `colors.toml`. The file is tiny, so it is written where the change
//! happens: whole, through a sibling file and a rename, so that the last change wins.

use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::PathBuf;

use tt_core::Rgb;
use tt_core::color::Recent;

/// What became of a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// Nothing differed; the file was not touched.
    Unchanged,
    Saved,
    /// Kept in memory only.
    NotSaved,
}

pub(crate) struct History {
    path: PathBuf,
    recent: Recent,
    /// The file holds something this app must not overwrite.
    unreadable: bool,
}

impl History {
    /// A missing file is an empty history. One that cannot be read or understood stays as it
    /// is for the whole run.
    pub(crate) fn load(path: PathBuf) -> Self {
        let read = match fs::read_to_string(&path) {
            Ok(text) => Recent::parse(&text).ok(),
            Err(error) if error.kind() == ErrorKind::NotFound => Some(Recent::default()),
            Err(_) => None,
        };
        if read.is_none() {
            tracing::warn!("the colour history cannot be read; it is left as it is");
        }
        Self {
            path,
            unreadable: read.is_none(),
            recent: read.unwrap_or_default(),
        }
    }

    /// Newest first.
    pub(crate) fn colors(&self) -> &[Rgb] {
        self.recent.colors()
    }

    pub(crate) fn add(&mut self, color: Rgb, limit: usize) -> Change {
        self.change(|recent| recent.add(color, limit))
    }

    pub(crate) fn remove(&mut self, color: Rgb) -> Change {
        self.change(|recent| recent.remove(color))
    }

    pub(crate) fn clear(&mut self) -> Change {
        self.change(Recent::clear)
    }

    pub(crate) fn trim(&mut self, limit: usize) -> Change {
        self.change(|recent| recent.trim(limit))
    }

    fn change(&mut self, edit: impl FnOnce(&mut Recent)) -> Change {
        let before = self.recent.colors().to_vec();
        edit(&mut self.recent);
        if self.recent.colors() == before {
            Change::Unchanged
        } else if !self.unreadable && self.save() {
            Change::Saved
        } else {
            Change::NotSaved
        }
    }

    fn save(&self) -> bool {
        let partial = self.path.with_extension("toml.tmp");
        let written = self
            .path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::File::create(&partial))
            .and_then(|mut file| {
                file.write_all(self.recent.to_text().as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&partial, &self.path));
        match written {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "the colour history was not saved");
                // nothing to do if it was never made
                let _ = fs::remove_file(&partial);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
