//! What the settings page says about text recognition.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use tt_win::ocr::tesseract::{Status, Tesseract};
use tt_win::ocr::{self, Language};

/// Who reads Vietnamese on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vietnamese {
    Windows,
    Downloaded,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRecognition {
    /// The names of the languages Windows reads.
    pub windows: Vec<String>,
    pub vietnamese: Vietnamese,
    /// Tesseract is installed, whoever reads Vietnamese: it can be removed.
    pub installed: bool,
    /// Megabytes the download takes.
    pub download_mb: u64,
}

/// `local_data` holds the `ocr` folder. Lists names and sizes only; nothing is read or
/// downloaded.
pub fn text_recognition(local_data: &Path) -> TextRecognition {
    let windows = ocr::languages().unwrap_or_default();
    state(&windows, &Tesseract::new(local_data.join("ocr")))
}

/// Counts installs and removals of the engine, so that the page lists again only then.
static CHANGES: AtomicU64 = AtomicU64::new(0);

pub fn text_engine_changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

pub(crate) fn engine_changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

fn state(windows: &[Language], engine: &Tesseract) -> TextRecognition {
    let installed = engine.status() == Status::Installed;
    let vietnamese = if ocr::matching(windows, "vi").is_some() {
        Vietnamese::Windows
    } else if installed {
        Vietnamese::Downloaded
    } else {
        Vietnamese::Missing
    };
    TextRecognition {
        windows: windows.iter().map(|l| l.name.clone()).collect(),
        vietnamese,
        installed,
        download_mb: (engine.download_size() + 500_000) / 1_000_000,
    }
}
