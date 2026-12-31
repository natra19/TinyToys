//! The files of a recording: free space, the part file, moving it into place and saving one
//! that was left behind.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use tt_core::capture::names::free_name;
use tt_core::capture::record::recovery::{Scan, part_name, recovered_name, scan};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::core::PCWSTR;

use super::seekable;
use crate::atomic_file::move_new;

/// Bytes this user may still write to the drive of `folder`.
pub(crate) fn free_space(folder: &Path) -> Option<u64> {
    let mut wide: Vec<u16> = folder.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free = 0;
    // SAFETY: a terminated path and a valid out pointer.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The lesser of the free space of two folders, as far as it can be read. A recording fills
/// the drive of the file being written and ends on the drive of `folder`.
pub(crate) fn least_free(
    part: &Path,
    folder: &Path,
    free: impl Fn(&Path) -> Option<u64>,
) -> Option<u64> {
    let beside = part.parent().and_then(&free);
    [beside, free(folder)].into_iter().flatten().min()
}

/// A part file in `folder` for a recording to be called `name`, not yet created.
pub(crate) fn part_path(folder: &Path, name: &str) -> io::Result<PathBuf> {
    free_name(name, |candidate| {
        folder.join(candidate).exists() || folder.join(part_name(candidate)).exists()
    })
    .map(|free| folder.join(part_name(&free)))
    .ok_or_else(|| io::ErrorKind::AlreadyExists.into())
}

/// Moves `part` to `name` or the next free name beside it, never over a file.
pub(crate) fn publish(part: &Path, name: &str) -> io::Result<PathBuf> {
    let folder = part.parent().ok_or(io::ErrorKind::InvalidInput)?;
    // Another program may take the name between the look and the move.
    for _ in 0..3 {
        let free = free_name(name, |candidate| folder.join(candidate).exists())
            .ok_or(io::ErrorKind::AlreadyExists)?;
        let target = folder.join(free);
        match move_new(part, &target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// What the file holds. A failed read is an error: nothing is concluded from it.
pub(crate) fn examine(path: &Path) -> io::Result<Scan> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    scan(length, |at, into| {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(into)
    })
}

/// Cuts off what follows the first `length` bytes.
pub(crate) fn cut(path: &Path, length: u64) -> io::Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    if length < file.metadata()?.len() {
        file.set_len(length)?;
        file.sync_all()?;
    }
    Ok(())
}

/// What became of a part file that was left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recovery {
    /// Saved as `<name> (recovered).mp4`.
    Kept(PathBuf),
    /// It held no video and was deleted.
    Removed,
    /// It holds something that cannot be made into a video here: left as it is.
    Unclear,
    Missing,
}

/// Saves an interrupted recording. Only for a file the caller knows a [`super::Recorder`] made,
/// and that no recorder is writing. On an error the file is left as it is.
pub fn recover(part: &Path) -> io::Result<Recovery> {
    let Some(name) = part.file_name().and_then(|n| n.to_str()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    if !part.try_exists()? {
        return Ok(Recovery::Missing);
    }
    match examine(part)? {
        Scan::Playable(length) => {
            cut(part, length)?;
            seekable::make_seekable(part);
            publish(part, &recovered_name(name)).map(Recovery::Kept)
        }
        Scan::Empty => {
            std::fs::remove_file(part)?;
            Ok(Recovery::Removed)
        }
        Scan::Unclear => Ok(Recovery::Unclear),
    }
}
