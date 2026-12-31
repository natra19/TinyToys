//! The pins of the Start menu, and the localised names of what they point at.
//!
//! The export is Microsoft's `Export-StartLayout`, run in a hidden Windows PowerShell: no
//! elevation, no change of the execution policy, no reading of Start's own database.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::{FOLDERID_System, SIGDN_NORMALDISPLAY};

use super::{Apartment, ShellTarget, folders, shell_item, take_string};
use crate::lane::Lane;

const EXPORT_LIMIT: Duration = Duration::from_secs(20);
const NAME_TIMEOUT: Duration = Duration::from_secs(3);
/// Far above any real Start layout.
const MAX_BYTES: u64 = 1 << 20;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The path travels in the environment, so that it never needs quoting.
const PATH_VARIABLE: &str = "TINYTOYS_START_EXPORT";
static LANE: Lane = Lane::new("qa-names");

#[cfg(test)]
mod tests;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("Windows PowerShell was not found")]
    NoPowerShell,
    #[error("the export could not be run: {0}")]
    Io(#[from] std::io::Error),
    #[error("the export took too long")]
    Timeout,
    #[error("the export failed with exit code {0}")]
    Failed(i32),
    #[error("the export is too large")]
    TooLarge,
}

/// A folder of our own under the user's temporary folder, removed with what is in it.
struct PrivateFolder(PathBuf);

impl PrivateFolder {
    fn new() -> std::io::Result<Self> {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let name = format!(
            "tinytoys-start-{}-{}-{nanos}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        // fails when it exists, so nobody else's folder is used
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            tracing::debug!(code = error.raw_os_error(), "a temporary folder stays");
        }
    }
}

/// The bytes `Export-StartLayout` writes: JSON on Windows 11, XML on Windows 10. Blocks for
/// at most twenty seconds; call it on a worker.
pub fn export_start_layout() -> Result<Vec<u8>, StartError> {
    let started = Instant::now();
    let system = folders::folder_path(&FOLDERID_System).ok_or(StartError::NoPowerShell)?;
    let powershell = Path::new(&system).join(r"WindowsPowerShell\v1.0\powershell.exe");
    if !powershell.is_file() {
        return Err(StartError::NoPowerShell);
    }
    let folder = PrivateFolder::new()?;
    let file = folder.0.join("layout.json");
    let child = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("Export-StartLayout -Path $env:{PATH_VARIABLE}"))
        .env(PATH_VARIABLE, &file)
        // a newer PowerShell that started us would break the module search of this one
        .env_remove("PSModulePath")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    wait(child, EXPORT_LIMIT)?;
    if std::fs::metadata(&file)?.len() > MAX_BYTES {
        return Err(StartError::TooLarge);
    }
    let bytes = std::fs::read(&file)?;
    tracing::debug!(
        bytes = bytes.len(),
        ms = started.elapsed().as_millis() as u64,
        "exported the Start layout"
    );
    Ok(bytes)
}

/// Waits for the process we started; kills it when it takes too long.
fn wait(mut child: Child, limit: Duration) -> Result<(), StartError> {
    let handle = HANDLE(child.as_raw_handle());
    let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: the handle belongs to `child`, which lives until the end of this function.
    if unsafe { WaitForSingleObject(handle, millis) } != WAIT_OBJECT_0 {
        // by our own handle, so it cannot be another process
        let _ = child.kill();
        let _ = child.wait();
        return Err(StartError::Timeout);
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(StartError::Failed(status.code().unwrap_or(-1)))
    }
}

/// The name Windows shows for the target, in the user's language. `None` when it is not
/// there, or on a network path. Blocks for at most three seconds.
pub fn display_name(target: &ShellTarget) -> Option<String> {
    if let ShellTarget::File(path) | ShellTarget::Folder(path) = target
        && super::location::of(path) != super::location::Location::Local
    {
        return None;
    }
    let target = target.clone();
    LANE.run(NAME_TIMEOUT, move |_| {
        let _apartment = Apartment::enter().ok()?;
        let item = shell_item(&target).ok()?;
        // SAFETY: a plain getter on a live item; `take_string` frees the result.
        let name = unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?;
        Some(take_string(name)).filter(|name| !name.is_empty())
    })
    .ok()
    .flatten()
}
