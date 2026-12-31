//! The pictures written only so that they can be dragged: kept in `capture-temp` until the next
//! start of the app, because a target may read a file long after the drop.

use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Once;

use tt_core::capture::temp_names::is_temp_file;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};

/// Deletes what earlier runs left in `folder`. Only the first call of a process does anything,
/// so that switching the tool off and on never deletes a file a target may still read. Write
/// the files with [`crate::png_file::save_new`].
pub fn clean_at_start(folder: &Path) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(error) = clean(folder)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(kind = ?error.kind(), "couldn't clean the capture temp folder");
        }
    });
}

fn is_link(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

/// Deletes this feature's files directly inside `folder`: no sub-folders, and nothing if the
/// folder or an entry is a link or junction.
fn clean(folder: &Path) -> io::Result<()> {
    // Held without delete sharing, so the folder cannot be swapped for a junction meanwhile.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(folder)?;
    let metadata = held.metadata()?;
    if !metadata.is_dir() || is_link(metadata.file_attributes()) {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let ours = entry.file_name().to_str().is_some_and(is_temp_file);
        // From the directory listing: a link is not followed.
        let metadata = entry.metadata()?;
        if ours && metadata.is_file() && !is_link(metadata.file_attributes()) {
            // A target may hold it open; it goes at a later start.
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
