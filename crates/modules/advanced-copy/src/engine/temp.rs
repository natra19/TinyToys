//! The files behind the file formats: unique names, removed after 24 hours.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tt_core::convert::{FileKind, LocalTime, is_expired, temp_file_name};

/// Pastes within one second that still get a name of their own.
const MAX_SAME_NAME: u32 = 1000;
const PREFIX: &str = "TinyToys_";

/// Removes this app's files older than 24 hours. A file that is in use stays.
pub(crate) fn cleanup(folder: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        let expired = entry
            .metadata()
            .and_then(|meta| Ok(meta.is_file() && is_expired(meta.modified()?, now)));
        if ours && expired.unwrap_or(false) && fs::remove_file(entry.path()).is_err() {
            tracing::warn!("an old temporary file could not be removed");
        }
    }
}

/// Writes a new file and returns its path; `_2`, `_3`, ... when the name is taken.
pub(crate) fn write(
    folder: &Path,
    kind: FileKind,
    time: LocalTime,
    contents: &[u8],
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = temp_file_name(kind, time);
    let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    for number in 1..=MAX_SAME_NAME {
        let path = if number == 1 {
            folder.join(&name)
        } else {
            folder.join(format!("{stem}_{number}.{extension}"))
        };
        match File::create_new(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(contents) {
                    drop(file);
                    // a half-written file is of no use to anyone
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
