//! The words of the reading panel.

use std::path::Path;

use tt_win::ocr::OcrError;
use tt_win::ocr::fod::FodError;
use tt_win::ocr::tesseract::{InstallError, RunError};

pub(crate) const CANT_READ: &str = "Couldn\u{2019}t read the text.";
pub(crate) const NO_READER: &str = "Windows has no reader for this language. Choose another.";
pub(crate) const NO_TEXT: &str = "No text found in this area.";
pub(crate) const HINT: &str = "Read on this PC. You can edit before copying.";
pub(crate) const OFFER_TITLE: &str = "Ti\u{1ebf}ng Vi\u{1ec7}t is not installed";
pub(crate) const NO_MEMORY: &str = "Not enough memory for this picture.";
pub(crate) const COPIED: &str = "Copied";
pub(crate) const NOT_COPIED: &str = "Clipboard is busy. Try again.";
pub(crate) const NOT_OPENED: &str = "Couldn\u{2019}t open the link.";
pub(crate) const SETTINGS_NOT_OPENED: &str = "Couldn\u{2019}t open Windows Settings.";
pub(crate) const READY: &str =
    "Ti\u{1ebf}ng Vi\u{1ec7}t is ready. Use Read text or QR code on a capture.";
pub(crate) const DOWNLOAD_GOES_ON: &str =
    "You can close this panel; the download goes on. Cancel stops it.";
pub(crate) const WINDOWS_INSTALL_GOES_ON: &str = "Approve the Windows permission prompt if asked. You can close this panel while Windows \
     finishes installing.";
pub(crate) const WINDOWS_INSTALLING_NOTE: &str = "Downloading from Windows Update\u{2026}";
pub(crate) const ENGINE_WINDOWS_TIP: &str = "Engine: Windows text recognition (on this PC).";
pub(crate) const ENGINE_TESSERACT_TIP: &str = "Engine: Tesseract (downloaded, on this PC).";
const TOO_LONG: &str = "Reading took too long. Try a smaller area.";
const TOO_MUCH: &str = "There is too much text here. Try a smaller area.";

/// `16 MB`, rounded to the nearest.
pub(crate) fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

pub(crate) fn offer_body(size: u64) -> String {
    format!(
        "Windows has no reader for Vietnamese here. Download the Tesseract engine and Vietnamese \
         data: about {} MB, from nuget.org and github.com. It is a third-party build, not made by \
         TinyToys, and is checked by its hash. No administrator permission is needed and your \
         picture is not sent anywhere.",
        megabytes(size)
    )
}

pub(crate) fn windows_offer_title(name: &str, packaged: bool) -> String {
    if packaged {
        format!("Install {name} in Windows Settings")
    } else {
        format!("{name} is not installed")
    }
}

pub(crate) fn windows_offer_body(
    name: &str,
    english_name: &str,
    capability: &str,
    packaged: bool,
) -> String {
    let label = if name == english_name {
        name.to_owned()
    } else {
        format!("{name} ({english_name})")
    };
    if packaged {
        format!(
            "The Store version of TinyToys cannot ask for administrator permission to install \
             Windows features. Open Windows Language settings, add {label}, and install its \
             Optical character recognition feature."
        )
    } else {
        format!(
            "TinyToys will ask Windows to download text recognition for {label} ({capability}) \
             from Windows Update. Windows will ask for administrator permission. Your picture is \
             not sent anywhere."
        )
    }
}

pub(crate) fn windows_ready(name: &str) -> String {
    format!("{name} is ready. Use Read text or QR code on a capture.")
}

/// `2.5 of 16.3 MB, from nuget.org and github.com`
pub(crate) fn progress(received: u64, total: u64) -> String {
    let shown = |bytes: u64| bytes as f64 / 1e6;
    format!(
        "{:.1} of {:.1} MB, from nuget.org and github.com",
        shown(received),
        shown(total)
    )
}

/// `None` when it was cancelled: nothing to say.
pub(crate) fn windows_error(error: OcrError) -> Option<&'static str> {
    Some(match error {
        OcrError::Cancelled => return None,
        OcrError::NoReader => NO_READER,
        OcrError::TimedOut => TOO_LONG,
        OcrError::TooMuchText => TOO_MUCH,
        OcrError::Windows(code) => {
            tracing::warn!(code, "Windows could not read");
            CANT_READ
        }
    })
}

pub(crate) fn engine_error(error: &RunError) -> Option<&'static str> {
    Some(match error {
        RunError::Cancelled => return None,
        RunError::NotInstalled => "The Tesseract engine is not installed.",
        RunError::Damaged => {
            "The Tesseract files are damaged or were changed. Remove the engine in Settings, \
             then download it again."
        }
        RunError::RuntimeMissing => "Tesseract needs the Microsoft Visual C++ Redistributable.",
        RunError::TimedOut => TOO_LONG,
        RunError::PictureTooLarge => {
            "Tesseract reads pictures up to 40 megapixels. Select a smaller area."
        }
        RunError::TooMuchText => TOO_MUCH,
        RunError::Failed(code) => {
            tracing::warn!(code, "Tesseract failed");
            CANT_READ
        }
        RunError::Start(kind) => {
            tracing::warn!(?kind, "Tesseract did not start");
            CANT_READ
        }
    })
}

pub(crate) fn install_error(error: &InstallError) -> Option<String> {
    let text = match error {
        InstallError::Cancelled => return None,
        InstallError::Network(_) => {
            "Download failed. Check the connection and try again. Nothing was installed."
        }
        InstallError::Refused(status) => {
            return Some(format!(
                "Download failed: the server answered {status}. Nothing was installed."
            ));
        }
        InstallError::Mismatch => {
            "Download failed: a file was not the expected one. Nothing was installed."
        }
        InstallError::DiskFull => "Download failed: the disk is full. Nothing was installed.",
        InstallError::Folder(_) => {
            "Download failed: the engine folder can\u{2019}t be written. Nothing was installed."
        }
        InstallError::Busy => "The engine is in use. Try again in a moment.",
        InstallError::Occupied(folder) => {
            return Some(format!(
                "The folder {} holds files TinyToys did not put there. Move them somewhere else, \
                 then try again. Nothing was downloaded.",
                shown(folder)
            ));
        }
    };
    Some(text.to_owned())
}

/// `None` when cancelled by the user while waiting.
pub(crate) fn fod_error(error: FodError) -> Option<String> {
    let text = match error {
        FodError::Cancelled => return None,
        FodError::UserCancelled => {
            "Administrator permission was not granted. Nothing was installed."
        }
        FodError::Offline => {
            "Could not reach Windows Update. Check your internet connection and try again."
        }
        FodError::BlockedByPolicy => {
            "Updates are managed by your organization and blocked this Windows feature. Install \
             it from Windows Settings or contact your IT administrator."
        }
        FodError::SourceMissing => {
            "Windows could not find the files for this language. Check your connection or update \
             policy, or install it from Windows Settings."
        }
        FodError::Packaged => {
            "The Store version of TinyToys cannot elevate to install Windows features. Install it \
             from Windows Settings."
        }
        FodError::Redirected => {
            "TinyToys did not ask Windows to install this language because a per-user registry \
             setting overrides elevated launches. Install it from Windows Settings instead."
        }
        FodError::DiskFull => "Installation failed: the disk is full. Nothing was installed.",
        FodError::AccessDenied => {
            "Administrator permission is required to install Windows language features."
        }
        FodError::RebootRequired => {
            "Windows installed this language, but needs a restart before it can read text."
        }
        FodError::UnknownLanguage | FodError::Launch => {
            "Windows could not start installing this language. Try again or use Windows Settings."
        }
        FodError::Failed(code) => {
            tracing::warn!(code, "DISM failed to install language feature");
            "Windows could not install this language. Try again or install it from Windows \
             Settings."
        }
    };
    Some(text.to_owned())
}

/// Whether a Windows FOD error is better resolved by opening Windows Settings.
pub(crate) fn fod_suggests_settings(error: FodError) -> bool {
    matches!(
        error,
        FodError::BlockedByPolicy
            | FodError::SourceMissing
            | FodError::Packaged
            | FodError::Redirected
            | FodError::Offline
    )
}

/// A folder of the user's local data, without their name: Explorer takes it as written.
fn shown(folder: &Path) -> String {
    let local = std::env::var_os("LOCALAPPDATA");
    match local.and_then(|local| folder.strip_prefix(local).ok()) {
        Some(below) => format!(r"%LOCALAPPDATA%\{}", below.display()),
        None => folder.display().to_string(),
    }
}

pub(crate) fn remove_error(error: &InstallError) -> &'static str {
    match error {
        InstallError::Busy => "The engine is in use. Try again in a moment.",
        _ => "Couldn\u{2019}t remove the text recognition engine.",
    }
}
