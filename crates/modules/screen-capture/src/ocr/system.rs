//! What reading needs from the machine, behind traits so that tests use stand-ins.

use std::path::PathBuf;

use tt_core::capture::Picture;
use tt_win::ocr::fod::{self, FodError};
use tt_win::ocr::tesseract::{InstallError, RunError, Status, Tesseract};
use tt_win::ocr::{self, Cancel, Language, OcrError};

/// The engines. Every call blocks and belongs on a worker thread.
pub(crate) trait Readers: Send + Sync {
    /// The languages Windows reads on this PC.
    fn languages(&self) -> Vec<Language>;
    fn user_languages(&self) -> Vec<String>;
    fn is_packaged(&self) -> bool;
    fn windows_read(
        &self,
        picture: &Picture,
        tag: &str,
        cancel: &Cancel,
    ) -> Result<String, OcrError>;
    fn install_windows_language(&self, tag: &str, cancel: &Cancel) -> Result<(), FodError>;
    fn installed(&self) -> bool;
    fn download_size(&self) -> u64;
    fn install(
        &self,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), InstallError>;
    fn engine_read(&self, picture: &Picture, cancel: &Cancel) -> Result<String, RunError>;
    fn remove(&self) -> Result<(), InstallError>;
}

pub(crate) struct System(Tesseract);

impl System {
    /// `root` is the `ocr` folder of the app's local data.
    pub(crate) fn new(root: PathBuf) -> Self {
        Self(Tesseract::new(root))
    }
}

impl Readers for System {
    fn languages(&self) -> Vec<Language> {
        ocr::languages().unwrap_or_else(|error| {
            tracing::warn!(%error, "the Windows readers were not listed");
            Vec::new()
        })
    }

    fn user_languages(&self) -> Vec<String> {
        ocr::user_languages().unwrap_or_default()
    }

    fn is_packaged(&self) -> bool {
        fod::is_packaged()
    }

    fn windows_read(
        &self,
        picture: &Picture,
        tag: &str,
        cancel: &Cancel,
    ) -> Result<String, OcrError> {
        ocr::read(picture, tag, cancel)
    }

    fn install_windows_language(&self, tag: &str, cancel: &Cancel) -> Result<(), FodError> {
        fod::install(tag, cancel)
    }

    fn installed(&self) -> bool {
        self.0.status() == Status::Installed
    }

    fn download_size(&self) -> u64 {
        self.0.download_size()
    }

    fn install(
        &self,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), InstallError> {
        self.0.install(cancel, progress)
    }

    fn engine_read(&self, picture: &Picture, cancel: &Cancel) -> Result<String, RunError> {
        self.0.read(picture, cancel)
    }

    fn remove(&self) -> Result<(), InstallError> {
        self.0.remove()
    }
}

/// What the panel does for a click: clipboard, browser, Windows Settings. On the UI thread.
pub(crate) trait Hands {
    /// Copies as a normal entry.
    fn copy(&self, text: &str) -> bool;
    fn open_link(&self, url: &str) -> bool;
    fn open_language_settings(&self) -> bool;
}

pub(crate) struct Desktop;

impl Hands for Desktop {
    fn copy(&self, text: &str) -> bool {
        use tt_win::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};
        let items = vec![Item::Text(text.to_owned())];
        let written = clipboard::write(
            items,
            Retention::Normal,
            &Privacy::default(),
            None,
            READ_TIMEOUT,
        );
        written
            .map_err(|error| tracing::warn!(%error, "the text was not copied"))
            .is_ok()
    }

    fn open_link(&self, url: &str) -> bool {
        tt_win::shell::open_url(url)
            .map_err(|error| tracing::warn!(%error, "the link was not opened"))
            .is_ok()
    }

    fn open_language_settings(&self) -> bool {
        tt_win::shell::open_language_settings()
            .map_err(|error| tracing::warn!(%error, "Windows language settings did not open"))
            .is_ok()
    }
}
