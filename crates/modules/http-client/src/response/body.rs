//! A body as it arrives: in memory up to 8 MB, then in a temporary file that goes with it.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use tempfile::NamedTempFile;

/// Above this a body is held in a file.
pub(crate) const IN_MEMORY: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Bytes {
    memory: Vec<u8>,
    file: Option<NamedTempFile>,
    len: u64,
}

impl Bytes {
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    #[cfg(test)]
    pub(crate) fn in_file(&self) -> bool {
        self.file.is_some()
    }

    /// `folder` is made when the body first needs a file.
    pub(crate) fn push(&mut self, bytes: &[u8], folder: &Path) -> io::Result<()> {
        if self.file.is_none() && self.memory.len() + bytes.len() > IN_MEMORY {
            fs::create_dir_all(folder)?;
            let mut file = NamedTempFile::new_in(folder)?;
            file.write_all(&self.memory)?;
            self.memory = Vec::new();
            self.file = Some(file);
        }
        match &mut self.file {
            Some(file) => file.write_all(bytes)?,
            None => self.memory.extend_from_slice(bytes),
        }
        self.len += bytes.len() as u64;
        Ok(())
    }

    /// The first `most` bytes.
    pub(crate) fn read(&self, most: usize) -> io::Result<Vec<u8>> {
        match &self.file {
            None => Ok(self.memory[..self.memory.len().min(most)].to_vec()),
            Some(file) => {
                let mut handle = file.reopen()?;
                handle.seek(SeekFrom::Start(0))?;
                let mut out = Vec::new();
                handle.take(most as u64).read_to_end(&mut out)?;
                Ok(out)
            }
        }
    }
}

/// Removes what an earlier run left in the folder of large responses.
pub(crate) fn clear_folder(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        // one still open elsewhere stays and goes at the next start
        let _ = fs::remove_file(entry.path());
    }
}
