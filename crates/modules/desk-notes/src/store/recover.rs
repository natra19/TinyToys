//! What an interrupted write, delete or restore left behind.
//!
//! No text is removed unless the same or a newer version of it is in place. A leftover that
//! cannot be placed with certainty becomes a note of its own in Trash.

use std::collections::BTreeMap;
use std::path::Path;

use tt_core::notes::{Document, NoteId};
use tt_win::atomic_file::move_new;

use super::Store;
use super::files::{self, Found, Leftover, LeftoverKind, Stamp};

struct Candidate {
    leftover: Leftover,
    found: Found,
}

/// Readable leftovers of one note; the others stay untouched.
fn readable(leftovers: Vec<Leftover>) -> Vec<Candidate> {
    leftovers
        .into_iter()
        .filter_map(|leftover| {
            let found = files::read(&leftover.path).ok().flatten()?;
            Some(Candidate { leftover, found })
        })
        .collect()
}

/// The newest whole version, else the newest partial one that has text.
fn best_for_missing(candidates: &[Candidate]) -> Option<usize> {
    let rank = |c: &Candidate| {
        let complete = matches!(c.leftover.kind, LeftoverKind::Complete(_));
        let whole = c.leftover.kind != LeftoverKind::Partial;
        (whole, c.found.modified, complete)
    };
    (0..candidates.len())
        .filter(|&i| !candidates[i].found.text.is_empty())
        .max_by_key(|&i| rank(&candidates[i]))
}

impl Store {
    pub(super) fn recover(&self) {
        let trash = self.trash_dir().ok();
        for folder in [Some(self.notes.as_path()), trash].into_iter().flatten() {
            let Ok(leftovers) = files::leftovers(folder) else {
                continue;
            };
            let mut by_id: BTreeMap<NoteId, Vec<Leftover>> = BTreeMap::new();
            for leftover in leftovers {
                by_id.entry(leftover.id).or_default().push(leftover);
            }
            for (id, leftovers) in by_id {
                self.recover_note(folder, id, leftovers);
            }
        }
        self.finish_deletes();
        self.recover_layout();
    }

    /// Settles the leftovers of one note, so that a delete cannot bring it back.
    pub(super) fn settle(&self, folder: &Path, id: NoteId) {
        if let Ok(mut leftovers) = files::leftovers(folder) {
            leftovers.retain(|l| l.id == id);
            self.recover_note(folder, id, leftovers);
        }
    }

    fn recover_note(&self, folder: &Path, id: NoteId, leftovers: Vec<Leftover>) {
        let target = folder.join(files::note_name(id));
        let mut candidates = readable(leftovers);
        if !files::exists(&target)
            && let Some(best) = best_for_missing(&candidates)
        {
            let best = candidates.swap_remove(best);
            if let Err(error) = move_new(&best.leftover.path, &target) {
                tracing::warn!(%id, kind = ?error.kind(), "could not restore a note");
                return;
            }
            tracing::info!(%id, "restored a note from a leftover file");
        }
        // Unreadable or still missing: nothing can be compared, so nothing is removed.
        let Ok(Some(current)) = files::read(&target) else {
            return;
        };
        let current = promote(&target, &mut candidates, current.text);
        for candidate in candidates {
            let text = &candidate.found.text;
            let superseded = candidate.leftover.kind == LeftoverKind::Backup;
            if superseded || current.starts_with(text.as_str()) {
                files::remove_quietly(&candidate.leftover.path);
            } else {
                self.keep_in_trash(id, &candidate.leftover.path);
            }
        }
    }

    /// Positions only, so the newest complete version is enough and the rest can go.
    fn recover_layout(&self) {
        let Ok(mut leftovers) = files::leftovers_of(&self.layout) else {
            return;
        };
        leftovers.sort_by_key(|(path, kind)| {
            let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            (*kind != LeftoverKind::Partial, modified)
        });
        for (path, kind) in leftovers.into_iter().rev() {
            if kind != LeftoverKind::Partial && !files::exists(&self.layout) {
                if let Err(error) = move_new(&path, &self.layout) {
                    tracing::warn!(kind = ?error.kind(), "could not restore the layout");
                }
            } else {
                files::remove_quietly(&path);
            }
        }
    }

    /// Moves a version that has no place of its own into Trash under a new id.
    /// False if the version is still where it was.
    pub(super) fn keep_in_trash(&self, id: NoteId, path: &Path) -> bool {
        let Ok(trash) = self.trash_dir() else {
            return false;
        };
        if let Err(error) = std::fs::create_dir_all(trash) {
            tracing::warn!(%id, kind = ?error.kind(), "another version stays");
            return false;
        }
        let moved = self
            .free_id(id)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::AlreadyExists))
            .and_then(|free| move_new(path, &trash.join(files::note_name(free))));
        match &moved {
            Ok(()) => tracing::info!(%id, "kept another version in the trash"),
            Err(error) => tracing::warn!(%id, kind = ?error.kind(), "another version stays"),
        }
        moved.is_ok()
    }

    /// Notes marked as deleted that were not moved yet.
    fn finish_deletes(&self) {
        let Ok(ids) = files::note_ids(&self.notes) else {
            return;
        };
        for id in ids {
            let path = self.note_path(id);
            let marked = matches!(
                files::read(&path),
                Ok(Some(found)) if Document::parse(&found.text).meta.deleted.is_some()
            );
            if marked && let Err(error) = self.move_file_to_trash(id) {
                tracing::warn!(%id, %error, "could not finish a delete");
            }
        }
    }
}

/// Finishes a save that was complete but not yet in place: the newest leftover written to
/// replace exactly what `target` holds. Returns what `target` holds afterwards.
fn promote(target: &Path, candidates: &mut Vec<Candidate>, current: String) -> String {
    let base = LeftoverKind::Complete(Some(Stamp::of(&current)));
    let newest = (0..candidates.len())
        .filter(|&i| candidates[i].leftover.kind == base)
        .max_by_key(|&i| candidates[i].found.modified);
    let Some(index) = newest else {
        return current;
    };
    let newer = candidates.swap_remove(index);
    match files::swap_in(target, &newer.leftover.path) {
        Ok(backup) => {
            files::remove_quietly(&backup);
            newer.found.text
        }
        // It stays where it is for the next start.
        Err(error) => {
            tracing::warn!(kind = ?error.kind(), "could not finish a save");
            current
        }
    }
}
