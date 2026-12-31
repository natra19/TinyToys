//! Errors without paths or content.

use std::io;

/// Why the file system refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IoFailure {
    #[error("another program is using the file")]
    Locked,
    #[error("the file or folder cannot be written")]
    Denied,
    #[error("the disk is full")]
    DiskFull,
    #[error("the file system failed: {0}")]
    Other(io::ErrorKind),
}

const ACCESS_DENIED: i32 = 5;
const WRITE_PROTECT: i32 = 19;
const SHARING_VIOLATION: i32 = 32;
const LOCK_VIOLATION: i32 = 33;
const HANDLE_DISK_FULL: i32 = 39;
const DISK_FULL: i32 = 112;
const UNABLE_TO_REMOVE_REPLACED: i32 = 1175;
const UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1177;

impl From<io::Error> for IoFailure {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(SHARING_VIOLATION | LOCK_VIOLATION) => IoFailure::Locked,
            // `ReplaceFileW` could not finish: something holds one of the files.
            Some(UNABLE_TO_REMOVE_REPLACED..=UNABLE_TO_MOVE_REPLACEMENT_2) => IoFailure::Locked,
            Some(ACCESS_DENIED | WRITE_PROTECT) => IoFailure::Denied,
            Some(HANDLE_DISK_FULL | DISK_FULL) => IoFailure::DiskFull,
            _ => match error.kind() {
                io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                    IoFailure::Denied
                }
                io::ErrorKind::StorageFull => IoFailure::DiskFull,
                kind => IoFailure::Other(kind),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("there is no such note")]
    NotFound,
    #[error("the note cannot be read")]
    Unreadable,
    #[error("the note still has text")]
    NotEmpty,
    #[error(transparent)]
    Io(#[from] IoFailure),
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        StoreError::Io(error.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    #[error("the file changed on disk")]
    Conflict,
    #[error("the file was deleted")]
    Missing,
    #[error(transparent)]
    Io(#[from] IoFailure),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        SaveError::Io(error.into())
    }
}
