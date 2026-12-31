//! Detecting that a file changed or went away on disk. Content decides, not times: a mere touch
//! is no change and a restored time stamp hides none.

use std::fmt;
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::Path;
use std::str::FromStr;

use super::files::disk;

/// What the content of a file was when it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    length: u64,
    hash: u64,
}

impl Stamp {
    pub fn of(bytes: &[u8]) -> Self {
        // Fixed keys, so a stamp kept in `tabs.bin` holds across starts of one build.
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        Self {
            length: bytes.len() as u64,
            hash: hasher.finish(),
        }
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x}.{:x}", self.length, self.hash)
    }
}

impl FromStr for Stamp {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (length, hash) = text.split_once('.').ok_or(())?;
        Ok(Self {
            length: u64::from_str_radix(length, 16).map_err(drop)?,
            hash: u64::from_str_radix(hash, 16).map_err(drop)?,
        })
    }
}

/// What a save may replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expected {
    /// Only the content that was read.
    Unchanged(Stamp),
    /// The user chose `Overwrite file`. A broken or newer file is still left alone.
    Overwrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    Unchanged,
    Changed,
    Removed,
    /// Not a plain file, too large or not readable now.
    Unreadable,
}

pub(crate) fn state_of(path: &Path, stamp: Stamp) -> DiskState {
    match disk::read(path) {
        Ok(bytes) if Stamp::of(&bytes) == stamp => DiskState::Unchanged,
        Ok(_) => DiskState::Changed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DiskState::Removed,
        Err(_) => DiskState::Unreadable,
    }
}
