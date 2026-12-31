//! File names, bounded reads and the atomic write.
//!
//! A write goes `<name>.<token>.tt-tmp` (being written), then `.tt-new` (complete and flushed),
//! then takes the place of `<name>`, whose old content is `.tt-bak` until removed. So a `.tt-new`
//! is always whole and a `.tt-tmp` may be cut short.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tt_core::notes::{MAX_NOTE_BYTES, NoteId};
use tt_win::atomic_file::{move_new, replace_file};

/// Far above any note this app writes; larger files are reported as unreadable.
/// The slack is for the front matter a file without it may gain.
const MAX_FILE_BYTES: u64 = 4 * MAX_NOTE_BYTES as u64 + 4096;

/// What the content of a file was. Times are left out on purpose: a coarse clock or a
/// restored timestamp must not hide a change, and a mere touch is not one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    length: u64,
    hash: u64,
}

impl Stamp {
    pub(super) fn of(text: &str) -> Stamp {
        let mut hasher = DefaultHasher::new();
        hasher.write(text.as_bytes());
        Stamp {
            length: text.len() as u64,
            hash: hasher.finish(),
        }
    }

    pub(super) fn tag(self) -> String {
        format!("{:x}.{:016x}", self.length, self.hash)
    }
}

pub(super) struct Found {
    pub text: String,
    pub modified: Option<SystemTime>,
}

pub(super) enum ReadError {
    /// Not a plain file, too large or not UTF-8.
    Unreadable,
    Io(io::Error),
}

/// `Ok(None)` if nothing has this name. Links are not followed.
pub(super) fn read(path: &Path) -> Result<Option<Found>, ReadError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ReadError::Io(error)),
    };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(ReadError::Unreadable);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut bytes))
        .map_err(ReadError::Io)?;
    let text = String::from_utf8(bytes).map_err(|_| ReadError::Unreadable)?;
    Ok(Some(Found {
        text,
        modified: meta.modified().ok(),
    }))
}

/// Whether anything, a folder or a link included, has this name.
pub(super) fn exists(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// `id`, then other ids of the same second: where a note or copy goes when `id` is taken.
pub(crate) fn ids_from(id: NoteId) -> impl Iterator<Item = NoteId> {
    let next = |id: &NoteId| {
        let text = id.to_string();
        let (time, random) = text.rsplit_once('-')?;
        let random = u16::from_str_radix(random, 16).ok()?;
        format!("{time}-{:04x}", random.wrapping_add(0x6d2b))
            .parse()
            .ok()
    };
    std::iter::successors(Some(id), next).take(1000)
}

pub(super) fn note_name(id: NoteId) -> String {
    format!("{id}.md")
}

fn parse_note_name(name: &str) -> Option<NoteId> {
    let (stem, extension) = name.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("md") {
        return None;
    }
    stem.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftoverKind {
    /// Possibly cut short.
    Partial,
    /// Complete, and written to replace the content with this stamp.
    Complete(Option<Stamp>),
    Backup,
}

pub(super) struct Leftover {
    pub id: NoteId,
    pub path: PathBuf,
    pub kind: LeftoverKind,
}

/// `<id>.md.<token>[.<length>.<hash>].tt-{tmp,new,bak}`; any other name is not ours.
fn parse_leftover(folder: &Path, name: &str) -> Option<Leftover> {
    let mut parts = name.split('.');
    let id: NoteId = parts.next()?.parse().ok()?;
    if parts.next()? != "md" {
        return None;
    }
    let kind = leftover_kind(&parts.collect::<Vec<_>>())?;
    Some(Leftover {
        id,
        path: folder.join(name),
        kind,
    })
}

/// The kind told by the dot-separated parts after the target's name.
fn leftover_kind(rest: &[&str]) -> Option<LeftoverKind> {
    Some(match rest {
        [_, "tt-tmp"] => LeftoverKind::Partial,
        [_, "tt-bak"] => LeftoverKind::Backup,
        [_, "tt-new"] => LeftoverKind::Complete(None),
        [_, length, hash, "tt-new"] => LeftoverKind::Complete(Some(Stamp {
            length: u64::from_str_radix(length, 16).ok()?,
            hash: u64::from_str_radix(hash, 16).ok()?,
        })),
        _ => return None,
    })
}

/// The leftovers of one file that is not a note.
pub(super) fn leftovers_of(target: &Path) -> io::Result<Vec<(PathBuf, LeftoverKind)>> {
    let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
        return Ok(Vec::new());
    };
    let prefix = format!("{}.", name.to_string_lossy());
    Ok(names(folder)?
        .iter()
        .filter_map(|n| {
            let rest: Vec<&str> = n.strip_prefix(&prefix)?.split('.').collect();
            Some((folder.join(n), leftover_kind(&rest)?))
        })
        .collect())
}

fn names(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        // Our names are ASCII, so a name that is not Unicode is foreign.
        if let Ok(name) = entry?.file_name().into_string() {
            names.push(name);
        }
    }
    Ok(names)
}

pub(super) fn note_ids(folder: &Path) -> io::Result<BTreeSet<NoteId>> {
    let names = names(folder)?;
    Ok(names.iter().filter_map(|n| parse_note_name(n)).collect())
}

pub(super) fn leftovers(folder: &Path) -> io::Result<Vec<Leftover>> {
    let names = names(folder)?;
    Ok(names
        .iter()
        .filter_map(|n| parse_leftover(folder, n))
        .collect())
}

/// Unique among the files of this and earlier runs.
fn token() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}-{:x}-{count:x}", std::process::id())
}

fn sibling(target: &Path, suffix: &str) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// A leftover that cannot be removed is dealt with at the next start.
pub(super) fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(kind = ?error.kind(), "could not remove a leftover file");
    }
}

fn write_flushed(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Gives `target` this content in one step. `base` is the content being replaced, `None` for a
/// new file, which never overwrites one. Returns the old content's backup, for the caller to
/// remove.
pub(super) fn write_atomic(
    target: &Path,
    bytes: &[u8],
    base: Option<Stamp>,
) -> io::Result<Option<PathBuf>> {
    let token = token();
    let partial = sibling(target, &format!("{token}.tt-tmp"));
    let tag = base.map(|stamp| format!(".{}", stamp.tag()));
    let complete = sibling(
        target,
        &format!("{token}{}.tt-new", tag.unwrap_or_default()),
    );
    let written = write_flushed(&partial, bytes).and_then(|()| move_new(&partial, &complete));
    if let Err(error) = written {
        // The caller still has the text.
        remove_quietly(&partial);
        return Err(error);
    }
    if base.is_none() {
        return match move_new(&complete, target) {
            Ok(()) => Ok(None),
            Err(error) => {
                remove_quietly(&complete);
                Err(error)
            }
        };
    }
    match swap_in(target, &complete) {
        Ok(backup) => Ok(Some(backup)),
        Err(error) => {
            if exists(target) {
                remove_quietly(&complete);
            }
            Err(error)
        }
    }
}

/// Renames a backup whose content is in no other place, so that recovery does not take it for
/// a superseded version.
pub(super) fn keep_backup(backup: &Path) {
    if let Err(error) = move_new(backup, &backup.with_extension("tt-new")) {
        tracing::error!(kind = ?error.kind(), "another version stays as a backup");
    }
}

/// Puts the finished file `complete` in the place of `target`. Returns the old content's backup.
/// On failure `complete` is left where it is.
pub(super) fn swap_in(target: &Path, complete: &Path) -> io::Result<PathBuf> {
    let backup = sibling(target, &format!("{}.tt-bak", token()));
    if let Err(error) = replace_file(target, complete, &backup) {
        // `ReplaceFileW` may fail after it moved the old file away.
        if !exists(target) && exists(&backup) {
            let _ = move_new(&backup, target).inspect_err(|e| {
                tracing::error!(kind = ?e.kind(), "the old file stays as a backup");
            });
        }
        return Err(error);
    }
    Ok(backup)
}
