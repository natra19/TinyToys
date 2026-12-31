//! Collection files and local data.
//!
//! The files are the user's: every write is atomic, a file that changed on disk is never
//! overwritten without saying so, a broken or newer file is left as it is, and nothing outside
//! the collection folder is read, written or deleted. No Win32 here: encryption and the Recycle
//! Bin come in through [`local::Protector`] and [`RecycleBin`].

pub mod conflicts;
pub mod files;
pub mod limits;
pub mod load;
pub mod local;
pub mod names;
pub mod ops;
pub mod order;
pub mod trust;

use std::io;
use std::path::Path;

pub use conflicts::{DiskState, Expected, Stamp};
pub use files::{FileError, FileModel};
pub use load::{EnvironmentNode, FolderNode, Loaded, Node, RequestNode, Tree};
pub use names::RelPath;
pub use ops::{CollectionDir, Created, Deleted, Moved};

/// Folders nest at most this deep below the collection folder.
pub const MAX_DEPTH: usize = 10;
/// Requests in one collection.
pub const MAX_REQUESTS: usize = 5_000;
/// Bytes of one file.
pub const MAX_FILE: u64 = 16 * 1024 * 1024;

/// `tt_win::atomic_file::move_new`: a rename that fails if the target exists, which the
/// standard library has no way to ask for.
pub type MoveNew = fn(&Path, &Path) -> io::Result<()>;

/// What recycling did. Nothing is ever deleted permanently in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recycled {
    Recycled,
    /// Windows cannot recycle this item (no Recycle Bin on the drive, too large): untouched.
    NotPossible,
}

/// `tt_win::recycle::recycle`, or a fake.
pub trait RecycleBin {
    fn recycle(&self, path: &Path) -> io::Result<Recycled>;
}

/// Why a collection operation did nothing. `Display` holds no path, name or content.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The file is not what was read. `current` is its stamp now.
    #[error("This file changed on disk")]
    Changed { current: Stamp },
    #[error("This file was removed from disk.")]
    Removed,
    #[error(transparent)]
    File(#[from] FileError),
    /// A link, or a path that is not a plain part of the collection.
    #[error("the path leads out of the collection")]
    Outside,
    #[error("a file with this name exists")]
    Exists,
    #[error("folders nest at most {MAX_DEPTH} deep")]
    TooDeep,
    #[error("the collection is too large")]
    TooLarge,
    #[error("this can't be done with this item")]
    NotAllowed,
    #[error("Couldn't save the file.")]
    Io(io::ErrorKind),
    /// What this PC keeps under the path could not be written; nothing was changed.
    #[error(transparent)]
    LocalData(#[from] local::LocalError),
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::AlreadyExists => Self::Exists,
            io::ErrorKind::NotFound => Self::Removed,
            kind => Self::Io(kind),
        }
    }
}

#[cfg(test)]
mod tests;
