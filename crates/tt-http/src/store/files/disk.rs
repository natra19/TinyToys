//! The only places that touch files: bounded reads and atomic writes.
//!
//! A write goes to a temporary file beside the target, is flushed and then takes the target's
//! name in one step, so a crash or full disk leaves the old or the new file.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::store::{MAX_FILE, MoveNew};

/// Temporary files of a write that was cut off; never read as part of a collection.
pub(crate) const TEMPORARY_PREFIX: &str = ".tt-";

/// The points at which a write can fail, for the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Create,
    Write,
    Sync,
    Place,
    Rename,
}

#[cfg(test)]
thread_local! {
    /// The step that fails on this thread, after this many passes over it.
    pub(crate) static FAIL: std::cell::Cell<Option<(Step, u32)>> =
        const { std::cell::Cell::new(None) };
}

fn step(_step: Step) -> io::Result<()> {
    #[cfg(test)]
    if let Some((failing, passes)) = FAIL.get()
        && failing == _step
    {
        if passes == 0 {
            return Err(io::ErrorKind::StorageFull.into());
        }
        FAIL.set(Some((failing, passes - 1)));
    }
    Ok(())
}

/// The content of a plain file of at most [`MAX_FILE`] bytes. Links are not followed.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    read_up_to(path, MAX_FILE)
}

pub(crate) fn read_up_to(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if meta.len() > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// What [`write`] may do with a file already at the target.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Existing {
    Keep,
    Replace,
}

/// The temporary file is removed on every failure.
pub(crate) fn write(target: &Path, bytes: &[u8], existing: Existing) -> io::Result<()> {
    let folder = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    step(Step::Create)?;
    let mut file = tempfile::Builder::new()
        .prefix(TEMPORARY_PREFIX)
        .suffix(".tmp")
        .tempfile_in(folder)?;
    step(Step::Write).inspect_err(|_| {
        // What a full disk leaves behind: a part of the content.
        let _ = file.write_all(&bytes[..bytes.len() / 2]);
    })?;
    file.write_all(bytes)?;
    step(Step::Sync)?;
    file.as_file().sync_all()?;
    step(Step::Place)?;
    match existing {
        Existing::Keep => file
            .persist_noclobber(target)
            .map(drop)
            .map_err(|error| error.error),
        Existing::Replace => tt_core::replace::replace(file, target),
    }
}

/// Renames with `move_new`, which fails if the target exists: the file system decides what is
/// the same name, never our case folding.
pub(crate) fn rename_new(move_new: MoveNew, from: &Path, to: &Path) -> io::Result<()> {
    step(Step::Rename)?;
    move_new(from, to)
}
