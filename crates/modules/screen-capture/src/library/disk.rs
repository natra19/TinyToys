//! What the window does to the machine. Every call but [`Disk::drag`] blocks and runs on the
//! worker thread; tests use a fake.

#![cfg_attr(test, allow(dead_code))]

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tt_core::capture::Picture;
use tt_core::convert::LocalTime;
use tt_win::clipboard::{Item as Clip, Privacy, Retention};
use tt_win::recycle::Recycle;
use tt_win::shell_items::IconImage;

use super::items::{self, Listing};

const CLIPBOARD: Duration = Duration::from_secs(5);

pub(crate) trait Disk: Send + Sync {
    fn scan(&self, folders: &[PathBuf]) -> Listing;
    fn today(&self) -> LocalTime;
    /// Windows' picture of a file, within a square of `side` pixels.
    fn thumbnail(&self, path: &Path, side: u32) -> Option<IconImage>;
    fn length(&self, path: &Path) -> Option<Duration>;
    fn load(&self, path: &Path) -> Option<Picture>;
    /// The picture as a capture's `Copy` puts it, and its file.
    fn copy_picture(&self, picture: &Picture, file: &Path) -> bool;
    fn copy_files(&self, files: &[PathBuf]) -> bool;
    fn copy_text(&self, text: String) -> bool;
    fn recycle(&self, path: &Path) -> io::Result<Recycle>;
    fn delete_for_good(&self, path: &Path) -> io::Result<()>;
    /// Never over another file.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// A file in the app Windows has for it, or a folder in Explorer.
    fn open(&self, path: &Path) -> bool;
    fn reveal(&self, path: &Path) -> bool;
    /// Starts a drag from our window `source`, on a thread of its own.
    fn drag(&self, files: Vec<PathBuf>, source: isize, done: Box<dyn FnOnce() + Send>);
}

/// Windows says what time it is where the user is.
fn local(time: SystemTime) -> LocalTime {
    tt_win::clock::local_time(time).unwrap_or(LocalTime {
        year: 1970,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    })
}

pub(crate) struct LiveDisk;

fn write(items: Vec<Clip>) -> bool {
    tt_win::clipboard::write(
        items,
        Retention::Normal,
        &Privacy::default(),
        None,
        CLIPBOARD,
    )
    .inspect_err(|error| tracing::warn!(%error, "the clipboard was not written"))
    .is_ok()
}

impl Disk for LiveDisk {
    fn scan(&self, folders: &[PathBuf]) -> Listing {
        items::scan(folders, local)
    }

    fn today(&self) -> LocalTime {
        local(SystemTime::now())
    }

    fn thumbnail(&self, path: &Path, side: u32) -> Option<IconImage> {
        tt_win::shell_items::load_thumbnail(path, side)
    }

    fn length(&self, path: &Path) -> Option<Duration> {
        tt_win::shell_items::media_duration(path)
    }

    fn load(&self, path: &Path) -> Option<Picture> {
        tt_win::png_file::load(path)
            .inspect_err(|error| tracing::warn!(kind = ?error.kind(), "a picture was not read"))
            .ok()
    }

    fn copy_picture(&self, picture: &Picture, file: &Path) -> bool {
        tt_win::image_clip::copy_with_file(picture, file.to_path_buf(), Retention::Normal)
            .inspect_err(|error| tracing::warn!(%error, "a capture was not copied"))
            .is_ok()
    }

    fn copy_files(&self, files: &[PathBuf]) -> bool {
        write(vec![Clip::Files(files.to_vec())])
    }

    fn copy_text(&self, text: String) -> bool {
        write(vec![Clip::Text(text)])
    }

    fn recycle(&self, path: &Path) -> io::Result<Recycle> {
        tt_win::recycle::recycle(path)
    }

    fn delete_for_good(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        tt_win::atomic_file::move_new(from, to)
    }

    fn open(&self, path: &Path) -> bool {
        // our own kinds of file, or a folder: nothing that runs
        let safe = path.is_dir() || (path.is_file() && items::Kind::of(path).is_some());
        safe && path
            .to_str()
            .is_some_and(|path| tt_win::shell::open_url(path).is_ok())
    }

    fn reveal(&self, path: &Path) -> bool {
        tt_win::shell::reveal_in_explorer(path).is_ok()
    }

    fn drag(&self, files: Vec<PathBuf>, source: isize, done: Box<dyn FnOnce() + Send>) {
        let started = tt_win::drag::start_many(files, source, move |outcome| {
            if let Err(error) = outcome {
                tracing::debug!(%error, "captures were not dragged");
            }
            done();
        });
        if let Err(error) = started {
            tracing::warn!(%error, "no drag");
        }
    }
}
