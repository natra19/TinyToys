//! The folder Tesseract lives in: install, check, remove. Only files of the plan are ever
//! written or deleted.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};

use tt_core::capture::Picture;

use super::child::{self, RunError};
use super::download::{Downloader, InstallError, sha256};
use super::plan::{FOLDER, Plan, PlanFile};
use crate::http::{Cancel, Session};

const FILE_SHARE_READ: u32 = 1;
const REPARSE_POINT: u32 = 0x400;
/// The folders of the plan below its own, deepest first, then itself.
const FOLDERS: [&str; 2] = ["tessdata", ""];

/// One install or removal at a time in this process.
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    /// Every file is there with its size. The checksums are checked before each start.
    Installed,
}

/// The downloaded engine below one folder.
pub struct Tesseract {
    root: PathBuf,
    plan: Plan,
}

impl Tesseract {
    /// `root` is the `ocr` folder of the app's local data.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            plan: Plan::published(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_plan(root: PathBuf, plan: Plan) -> Self {
        Self { root, plan }
    }

    pub fn status(&self) -> Status {
        let folder = self.folder();
        let there = |file: &PlanFile| {
            fs::metadata(folder.join(file.name))
                .is_ok_and(|found| found.is_file() && found.len() == file.size)
        };
        match self.plan.files.iter().all(there) {
            true => Status::Installed,
            false => Status::NotInstalled,
        }
    }

    /// Bytes [`Tesseract::install`] downloads.
    pub fn download_size(&self) -> u64 {
        self.plan.files.iter().map(PlanFile::packed_size).sum()
    }

    /// The licence texts of an installed engine.
    pub fn licences(&self) -> Vec<PathBuf> {
        let folder = self.folder();
        let names = self.plan.files.iter().map(|file| file.name);
        names
            .filter(|name| name.starts_with("licence-"))
            .map(|name| folder.join(name))
            .collect()
    }

    /// Downloads, checks and puts in place. Only call this for the user's click. Blocks;
    /// `progress` gets bytes received and bytes in total. Starts from nothing every time, and
    /// leaves nothing behind when it fails.
    pub fn install(
        &self,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), InstallError> {
        let _changing = changing()?;
        let partial = self.partial();
        self.delete(&partial)?;
        // found now, not after the download: a file of someone else keeps a folder in place
        for folder in [self.folder(), partial.clone()] {
            if self.foreign(&folder)? {
                return Err(InstallError::Occupied(folder));
            }
        }
        let installed = self.fill(&partial, cancel, progress).and_then(|()| {
            self.delete(&self.folder())?;
            Ok(fs::rename(&partial, self.folder())?)
        });
        if installed.is_err() {
            // What could not be deleted now is deleted by the next install or removal.
            let _ = self.delete(&partial);
        }
        installed
    }

    fn fill(
        &self,
        partial: &Path,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), InstallError> {
        for name in FOLDERS {
            fs::create_dir_all(partial.join(name))?;
        }
        let downloader = Downloader {
            session: Session::new()?,
            proxy: &self.plan.proxy,
            cancel,
        };
        let total = self.download_size();
        let mut done = 0;
        for file in &self.plan.files {
            let content = downloader.fetch(file, &mut |part| {
                done += part;
                progress(done, total);
            })?;
            let mut out = File::create_new(partial.join(file.name))?;
            out.write_all(&content)?;
            out.sync_all()?;
        }
        if cancel.is_cancelled() {
            return Err(InstallError::Cancelled);
        }
        Ok(())
    }

    /// Deletes what an install made. A file of someone else stays, and so does its folder.
    pub fn remove(&self) -> Result<(), InstallError> {
        let _changing = changing()?;
        self.delete(&self.partial())?;
        self.delete(&self.folder())
    }

    fn delete(&self, folder: &Path) -> Result<(), InstallError> {
        // Through a link, our names would delete somebody else's files.
        for name in FOLDERS {
            let linked = fs::symlink_metadata(folder.join(name))
                .is_ok_and(|found| found.file_attributes() & REPARSE_POINT != 0);
            if linked {
                return Err(InstallError::Folder(io::ErrorKind::Unsupported));
            }
        }
        for file in &self.plan.files {
            match fs::remove_file(folder.join(file.name)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                // A running engine holds its files open.
                Err(error) if matches!(error.raw_os_error(), Some(5 | 32)) => {
                    return Err(InstallError::Busy);
                }
                Err(error) => return Err(error.into()),
            }
        }
        for name in FOLDERS {
            // Fails, rightly, for a folder that holds something else.
            let _ = fs::remove_dir(folder.join(name));
        }
        Ok(())
    }

    /// The Vietnamese text of `picture`, lines split by `\n`; empty when there is none.
    /// Blocks: call it on a worker thread.
    pub fn read(&self, picture: &Picture, cancel: &Cancel) -> Result<String, RunError> {
        // Held until the program has ended: nothing can be swapped after it was checked.
        let _held = self.check()?;
        child::run(&self.folder(), &self.plan, picture, cancel)
    }

    /// Opens every file against writing and deleting, checks its content, and makes sure the
    /// folder holds nothing else that Windows might load.
    fn check(&self) -> Result<Vec<File>, RunError> {
        if self.status() == Status::NotInstalled {
            return Err(RunError::NotInstalled);
        }
        let folder = self.folder();
        let mut held = Vec::new();
        for file in &self.plan.files {
            let mut handle = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(folder.join(file.name))
                .map_err(|_| RunError::Damaged)?;
            let mut content = Vec::new();
            (&mut handle)
                .take(file.size + 1)
                .read_to_end(&mut content)
                .map_err(|_| RunError::Damaged)?;
            if content.len() as u64 != file.size || sha256(&content) != file.sha256 {
                return Err(RunError::Damaged);
            }
            held.push(handle);
        }
        if !matches!(self.foreign(&folder), Ok(false)) {
            return Err(RunError::Damaged);
        }
        Ok(held)
    }

    /// Whether `folder` holds an entry the plan does not name. A folder that is not there
    /// holds none.
    fn foreign(&self, folder: &Path) -> io::Result<bool> {
        for name in FOLDERS {
            let entries = match fs::read_dir(folder.join(name)) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let entry = entry?.file_name();
                let entry = entry.to_string_lossy();
                let path = match name {
                    "" => entry.into_owned(),
                    _ => format!("{name}/{entry}"),
                };
                let known = self.plan.files.iter().map(|file| file.name).any(|known| {
                    known == path || known.split_once('/').is_some_and(|k| k.0 == path)
                });
                if !known {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn folder(&self) -> PathBuf {
        self.root.join(FOLDER)
    }

    fn partial(&self) -> PathBuf {
        self.root.join(format!("{FOLDER}.partial"))
    }
}

fn changing() -> Result<MutexGuard<'static, ()>, InstallError> {
    match CHANGING.try_lock() {
        Ok(guard) => Ok(guard),
        // The lock guards no data.
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(InstallError::Busy),
    }
}
