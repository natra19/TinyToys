//! Window state, per machine. Losing it loses positions, never notes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tt_core::notes::NoteId;
use tt_core::notes::place::Stored;

use super::files::{self, ReadError, Stamp};
use super::{Store, StoreError};

/// Damaged layout files kept at most.
const KEPT_DAMAGED: u32 = 9;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoteState {
    pub open: bool,
    pub pinned: bool,
    pub rolled: bool,
    pub position: Option<Stored>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub all_hidden: bool,
    pub notes: BTreeMap<NoteId, NoteState>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FileForm {
    all_hidden: bool,
    notes: BTreeMap<String, NoteState>,
}

impl Store {
    /// No file and a damaged file both give an empty layout; a damaged one is kept aside. A
    /// file that cannot be read now is an error, so that it is not overwritten.
    pub fn load_layout(&self) -> Result<Layout, StoreError> {
        let form = match files::read(&self.layout) {
            Ok(None) => return Ok(Layout::default()),
            Ok(Some(found)) => toml::from_str::<FileForm>(&found.text).ok(),
            Err(ReadError::Unreadable) => None,
            Err(ReadError::Io(error)) => return Err(error.into()),
        };
        let Some(form) = form else {
            self.set_layout_aside()?;
            return Ok(Layout::default());
        };
        Ok(Layout {
            all_hidden: form.all_hidden,
            notes: form
                .notes
                .into_iter()
                .filter_map(|(id, state)| Some((id.parse().ok()?, state)))
                .collect(),
        })
    }

    /// Writes the layout, without the entries of notes that no longer exist.
    pub fn save_layout(&self, layout: &Layout) -> Result<(), StoreError> {
        let known = files::note_ids(&self.notes).ok();
        let form = FileForm {
            all_hidden: layout.all_hidden,
            notes: layout
                .notes
                .iter()
                .filter(|(id, _)| known.as_ref().is_none_or(|k| k.contains(id)))
                .map(|(id, state)| (id.to_string(), state.clone()))
                .collect(),
        };
        // Numbers, booleans and strings only: this cannot fail.
        let text = toml::to_string(&form)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
        if let Some(folder) = self.layout.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let base = match files::read(&self.layout) {
            Ok(Some(found)) => Some(Stamp::of(&found.text)),
            Ok(None) => None,
            Err(ReadError::Unreadable) => {
                self.set_layout_aside()?;
                None
            }
            Err(ReadError::Io(error)) => return Err(error.into()),
        };
        if let Some(backup) = files::write_atomic(&self.layout, text.as_bytes(), base)? {
            files::remove_quietly(&backup);
        }
        Ok(())
    }

    fn set_layout_aside(&self) -> Result<(), StoreError> {
        let mut aside = None;
        for number in 1..=KEPT_DAMAGED {
            let mut name = self.layout.clone().into_os_string();
            name.push(format!(".damaged-{number}"));
            let name = std::path::PathBuf::from(name);
            let free = !files::exists(&name);
            aside = Some(name);
            if free {
                break;
            }
        }
        if let Some(aside) = aside {
            // The last slot is reused when all are taken.
            if files::exists(&aside) {
                files::remove_quietly(&aside);
            }
            tt_win::atomic_file::move_new(&self.layout, &aside)?;
            tracing::warn!("the layout file was damaged and has been set aside");
        }
        Ok(())
    }
}
