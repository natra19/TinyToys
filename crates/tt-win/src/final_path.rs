//! Opening a file that a request file points to: links are resolved step by step so that no
//! network location is ever touched, and the trust test is made on the path of the handle.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_NAME_NORMALIZED, GetDriveTypeW, GetFinalPathNameByHandleW,
};
use windows::core::PCWSTR;

/// `DRIVE_REMOTE`: a mapped network drive.
const REMOTE_DRIVE: u32 = 4;
/// Links followed before giving up, as Windows does.
const MAX_LINKS: usize = 63;

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The path, or a link on it, leads to a network or device location. Nothing was opened.
    #[error("the path leads to a network or device location")]
    Network,
    /// Not an absolute path of a local drive, or too many links.
    #[error("the path can't be used")]
    Invalid,
    /// [`open_in_collection`] only.
    #[error("the file is not inside the collection")]
    Outside,
    #[error("the file can't be opened")]
    Io(io::ErrorKind),
}

impl From<io::Error> for OpenError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// A file opened for reading and the path it really has (`\\?\C:\…`). Read from this handle.
#[derive(Debug)]
pub struct Opened {
    pub file: File,
    pub path: PathBuf,
}

/// Opens the file at the absolute `path` unless it is, or leads to, a network location.
pub fn open_local(path: &Path) -> Result<Opened, OpenError> {
    let resolved = resolve(path)?;
    let file = File::open(resolved)?;
    if !file.metadata()?.is_file() {
        return Err(OpenError::Invalid);
    }
    let path = final_path(&file)?;
    // A link swapped in after the walk.
    local_drive(&path)?;
    Ok(Opened { file, path })
}

/// Opens a file of the collection whose folder is `root`, which the user opened and which may
/// itself be on a network share. Nothing outside `root` is looked at, and the path of the
/// handle must still be inside it. Files elsewhere go through [`open_local`].
pub fn open_in_collection(root: &Path, path: &Path) -> Result<Opened, OpenError> {
    let root = fs::canonicalize(root)?;
    let file = File::open(resolve_below(&root, path)?)?;
    if !file.metadata()?.is_file() {
        return Err(OpenError::Invalid);
    }
    let path = final_path(&file)?;
    // Both carry the case of the disk.
    if path == root || !path.starts_with(&root) {
        return Err(OpenError::Outside);
    }
    Ok(Opened { file, path })
}

/// `path` without `.` and `..` and without `\\?\`.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let simple = match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (None, Some(disk)) => PathBuf::from(disk),
        (None, None) => path.to_path_buf(),
    };
    let mut out = PathBuf::new();
    for component in simple.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The part of `path` below `root`, by the text alone: it only chooses what is walked, and the
/// walk starts at `root`.
fn rest_below(root: &Path, path: &Path) -> Result<PathBuf, OpenError> {
    let (root, path) = (plain(root), plain(path));
    let mut rest = path.components();
    for expected in root.components() {
        let same = rest.next().is_some_and(|found| {
            found.as_os_str().to_string_lossy().to_lowercase()
                == expected.as_os_str().to_string_lossy().to_lowercase()
        });
        if !same {
            return Err(OpenError::Outside);
        }
    }
    let rest = rest.as_path();
    if rest.as_os_str().is_empty() {
        Err(OpenError::Outside)
    } else {
        Ok(rest.to_path_buf())
    }
}

/// As [`resolve`], but every link has to stay below `root`.
fn resolve_below(root: &Path, path: &Path) -> Result<PathBuf, OpenError> {
    let mut pending = rest_below(root, path)?;
    let mut links = 0;
    'again: loop {
        let mut walked = root.to_path_buf();
        let mut components = pending.components();
        while let Some(component) = components.next() {
            walked.push(component);
            if !fs::symlink_metadata(&walked)?.file_type().is_symlink() {
                continue;
            }
            links += 1;
            if links > MAX_LINKS {
                return Err(OpenError::Invalid);
            }
            let target = fs::read_link(&walked)?;
            walked.pop();
            let next = walked.join(target).join(components.as_path());
            pending = rest_below(root, &next)?;
            continue 'again;
        }
        return Ok(walked);
    }
}

/// The path with its links replaced by their targets, looking at nothing that is not local.
fn resolve(path: &Path) -> Result<PathBuf, OpenError> {
    let mut pending = path.to_path_buf();
    let mut links = 0;
    'again: loop {
        local_drive(&pending)?;
        let mut walked = PathBuf::new();
        let mut components = pending.components();
        while let Some(component) = components.next() {
            walked.push(component);
            if !matches!(component, Component::Normal(_)) {
                continue;
            }
            if !fs::symlink_metadata(&walked)?.file_type().is_symlink() {
                continue;
            }
            links += 1;
            if links > MAX_LINKS {
                return Err(OpenError::Invalid);
            }
            let target = fs::read_link(&walked)?;
            walked.pop();
            // `join` keeps an absolute target as it is.
            pending = walked.join(target).join(components.as_path());
            continue 'again;
        }
        return Ok(walked);
    }
}

/// Fails for everything that is not on a local drive letter, without opening it.
fn local_drive(path: &Path) -> Result<(), OpenError> {
    let letter = match path.components().next() {
        Some(Component::Prefix(prefix)) if path.has_root() => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return Err(OpenError::Network),
        },
        _ => return Err(OpenError::Invalid),
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: the string is NUL-terminated and outlives the call.
    let drive = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    if drive == REMOTE_DRIVE {
        Err(OpenError::Network)
    } else {
        Ok(())
    }
}

/// The normalised path of an open file, links resolved, with a drive letter.
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: the handle belongs to `file`, which outlives the call; the buffer's length
        // is passed with it.
        let length = unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, FILE_NAME_NORMALIZED) }
            as usize;
        match length {
            0 => return Err(io::Error::last_os_error()),
            // Too small: `length` includes the terminator here.
            needed if needed >= buffer.len() => buffer.resize(needed + 1, 0),
            written => {
                let path = PathBuf::from(OsString::from_wide(&buffer[..written]));
                return Ok(path);
            }
        }
    }
}

#[cfg(test)]
mod tests;
