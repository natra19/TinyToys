//! What changes when the app runs from an MSIX package.
//!
//! Without package identity every function answers `false` or `None` and calls no `WinRT`.

pub mod startup_task;

use std::path::PathBuf;
use std::sync::OnceLock;

use windows::ApplicationModel::Activation::ActivationKind;
use windows::ApplicationModel::AppInstance;
use windows::Storage::ApplicationData;
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

use crate::OsError;

/// Whether this process has package identity.
pub fn has_identity() -> bool {
    static IDENTITY: OnceLock<bool> = OnceLock::new();
    *IDENTITY.get_or_init(|| {
        let mut length = 0;
        // SAFETY: a zero length with no buffer only asks for the size of the name.
        let status = unsafe { GetCurrentPackageFullName(&mut length, None) };
        // unpackaged processes get APPMODEL_ERROR_NO_PACKAGE
        status == ERROR_INSUFFICIENT_BUFFER
    })
}

/// The package's `LocalState` folder, which other programs see at the same path.
pub fn local_state() -> Result<Option<PathBuf>, OsError> {
    if !has_identity() {
        return Ok(None);
    }
    let path = ApplicationData::Current()?.LocalFolder()?.Path()?;
    Ok(Some(PathBuf::from(path.to_os_string())))
}

/// Whether Windows started this process through the package's startup task. Any error is "no".
pub fn started_by_startup_task() -> bool {
    // a packaged app gets the arguments on the first call only
    static STARTUP: OnceLock<bool> = OnceLock::new();
    *STARTUP.get_or_init(|| {
        has_identity()
            && AppInstance::GetActivatedEventArgs()
                .and_then(|arguments| arguments.Kind())
                .is_ok_and(|kind| kind == ActivationKind::StartupTask)
    })
}
