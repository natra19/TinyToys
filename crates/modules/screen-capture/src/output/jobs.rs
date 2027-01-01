//! The blocking part of an output: flattening, the clipboard and files. Runs on a worker.
//!
//! Nothing here logs a path or a pixel.

use std::borrow::Cow;
use std::io;
use std::path::PathBuf;

use tt_core::capture::Picture;
use tt_core::capture::names::{FileKind, file_name};
use tt_core::paths::Environment;
use tt_win::atomic_file::{self, Existing};
use tt_win::file_dialog::SaveTarget;
use tt_win::image_clip::{Copied, CopyError};
use tt_win::known_folders::{CaptureFolder, capture_folder};
use tt_win::png_file::{self, Bands};
use tt_win::text_raster::GdiText;

use super::resample::thumbnail;
use crate::library::edited_name;
use crate::render::{RenderError, TextCache, export, export_bands};
use crate::shot::Shot;

/// Rows flattened at a time for a file.
const BAND_ROWS: u32 = 1024;

/// Puts a picture on the clipboard; tests use a stand-in.
pub(crate) type Copier = fn(&Picture) -> Result<Copied, CopyError>;

#[derive(Debug)]
pub(crate) enum SaveTo {
    Nowhere,
    /// The screenshots folder, or over the file the capture already has.
    Folder {
        setting: String,
    },
    /// Beside the file that was opened, under a name of its own; later saves replace that.
    Beside(PathBuf),
    /// What the save dialog gave.
    Chosen(SaveTarget),
}

#[derive(Debug)]
pub(crate) struct Job {
    pub shot: Shot,
    pub copy: Option<Copier>,
    pub save: SaveTo,
    /// The size the card's picture may have.
    pub thumbnail: (u32, u32),
}

/// Why something was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Memory,
    Text,
    ClipboardBusy,
    Clipboard,
    DiskFull,
    Folder,
}

#[derive(Debug)]
pub(crate) struct Report {
    /// `None` when no copy was asked for.
    pub copy: Option<Result<Copied, Failure>>,
    pub save: Option<Result<PathBuf, Failure>>,
    pub thumbnail: Option<Picture>,
}

/// The picture has drawings, a crop or another size, so outputs are not the base pixels.
pub(crate) fn changed(shot: &Shot) -> bool {
    !shot.document.annotations().is_empty()
        || shot.document.crop() != shot.document.picture()
        || shot.document.is_resized()
}

fn text_cache() -> TextCache {
    TextCache::new(Box::new(GdiText))
}

/// The picture as every output gets it, without a copy when nothing is drawn on it.
pub(crate) fn flattened(shot: &Shot) -> Result<Cow<'_, Picture>, Failure> {
    if !changed(shot) {
        return Ok(Cow::Borrowed(&shot.base));
    }
    export(&shot.base, &shot.document, &mut text_cache())
        .map(Cow::Owned)
        .map_err(render_failure)
}

fn render_failure(error: RenderError) -> Failure {
    match error {
        RenderError::Text => Failure::Text,
        RenderError::Memory | RenderError::Empty | RenderError::Base => Failure::Memory,
    }
}

/// The rows of the flattened picture, a band at a time.
fn feed(shot: &Shot) -> impl FnOnce(&mut Bands<'_>) -> io::Result<()> + '_ {
    move |bands| {
        if !changed(shot) {
            return bands.write(shot.base.bgra());
        }
        let mut written = Ok(());
        export_bands(
            &shot.base,
            &shot.document,
            &mut text_cache(),
            BAND_ROWS,
            |band| {
                if written.is_ok() {
                    written = bands.write(band.bgra());
                }
            },
        )
        .map_err(io::Error::other)?;
        written
    }
}

fn file_failure(error: &io::Error) -> Failure {
    tracing::warn!(kind = ?error.kind(), "a capture was not saved");
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Failure::DiskFull,
        io::ErrorKind::OutOfMemory => Failure::Memory,
        _ => Failure::Folder,
    }
}

pub(crate) fn name_of(shot: &Shot) -> String {
    file_name(FileKind::Screenshot, shot.taken, None, "png")
}

fn save(shot: &Shot, to: SaveTo) -> Option<Result<PathBuf, Failure>> {
    let (width, height) = shot.document.output_size();
    let replace = |path: &PathBuf, bytes: &[u8]| atomic_file::write(path, bytes, Existing::Replace);
    let saved = match to {
        SaveTo::Nowhere => return None,
        SaveTo::Beside(original) => match &shot.saved {
            Some(path) => png_file::encode(width, height, feed(shot))
                .and_then(|bytes| replace(path, &bytes))
                .map(|()| path.clone()),
            None => {
                let name = original.file_name().unwrap_or_default().to_string_lossy();
                let folder = original.parent().unwrap_or(&original);
                png_file::save_new(folder, &edited_name(&name), width, height, feed(shot))
            }
        },
        SaveTo::Chosen(target) => png_file::encode(width, height, feed(shot))
            .and_then(|bytes| target.write(&bytes))
            .map(|()| target.path().to_path_buf()),
        SaveTo::Folder { setting } => match &shot.saved {
            Some(path) => png_file::encode(width, height, feed(shot))
                .and_then(|bytes| replace(path, &bytes))
                .map(|()| path.clone()),
            None => {
                let environment = Environment::from_process();
                match capture_folder(CaptureFolder::Screenshots, &setting, &environment) {
                    Ok(folder) => {
                        png_file::save_new(&folder, &name_of(shot), width, height, feed(shot))
                    }
                    Err(error) => {
                        tracing::warn!(%error, "no folder for captures");
                        return Some(Err(Failure::Folder));
                    }
                }
            }
        },
    };
    Some(saved.map_err(|error| file_failure(&error)))
}

pub(crate) fn run(job: Job) -> Report {
    let Job {
        shot,
        copy,
        save: to,
        thumbnail: (width, height),
    } = job;
    // one flattening for the clipboard and the card
    let flat = flattened(&shot);
    let picture = flat.as_deref().ok();
    let copy = copy.map(|copy| {
        let picture = flat.as_deref().map_err(|&failure| failure)?;
        copy(picture).map_err(|error| match error {
            CopyError::Clipboard(tt_win::clipboard::ClipboardError::Busy) => Failure::ClipboardBusy,
            CopyError::Memory => Failure::Memory,
            CopyError::Encode(error) if error.kind() == io::ErrorKind::OutOfMemory => {
                Failure::Memory
            }
            error => {
                tracing::warn!(%error, "a capture was not copied");
                Failure::Clipboard
            }
        })
    });
    let thumbnail = picture.and_then(|picture| thumbnail(picture, width, height));
    let save = save(&shot, to);
    Report {
        copy,
        save,
        thumbnail,
    }
}

/// The file a drag hands over when the capture has none: made in the temporary folder.
pub(crate) fn drag_file(shot: &Shot, temp: PathBuf) -> Result<PathBuf, Failure> {
    let (width, height) = shot.document.output_size();
    png_file::save_new(&temp, &name_of(shot), width, height, feed(shot))
        .map_err(|error| file_failure(&error))
}
