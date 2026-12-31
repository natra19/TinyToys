//! Moving files to the Recycle Bin.
//!
//! The shell deletes for good, without asking when its UI is off, what it cannot recycle. A
//! progress sink sees that before it happens and stops the operation.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{HRESULT, PCWSTR, Ref, implement};

/// `DRIVE_FIXED`: network and removable drives have no Recycle Bin.
const FIXED_DRIVE: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recycle {
    Recycled,
    /// No Recycle Bin on the drive, or the item is too large for it: nothing was touched.
    NotPossible,
}

/// Moves a file or folder to the Recycle Bin, or leaves it where it is. A link is moved, not
/// what it leads to. Never shows a window.
pub fn recycle(path: &Path) -> io::Result<Recycle> {
    std::fs::symlink_metadata(path)?;
    let Some(plain) = shell_path(path)? else {
        return Ok(Recycle::NotPossible);
    };
    // A thread of its own: the caller's apartment is not known.
    let outcome = std::thread::scope(|scope| scope.spawn(|| in_apartment(&plain)).join());
    let outcome = outcome.map_err(|_| io::Error::other("recycling panicked"))??;
    if outcome == Recycle::Recycled && std::fs::symlink_metadata(path).is_ok() {
        return Err(io::Error::other("the item is still there"));
    }
    Ok(outcome)
}

/// The path as the shell takes it; `None` if it is not on a fixed local drive.
fn shell_path(path: &Path) -> io::Result<Option<PathBuf>> {
    let absolute = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    if absolute.starts_with(r"\\?\UNC\") {
        return Ok(None);
    }
    let plain = PathBuf::from(absolute.strip_prefix(r"\\?\").unwrap_or(absolute));
    let mut components = plain.components();
    let letter = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) => letter,
            _ => return Ok(None),
        },
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    // Without `\\?\` Windows drops these, and another item would be named.
    for component in components {
        let text = component.as_os_str().to_string_lossy();
        if matches!(component, Component::Normal(_)) && text.ends_with(['.', ' ']) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let root: Vec<u16> = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0].into();
    // SAFETY: the string is NUL-terminated and outlives the call.
    let drive = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    Ok((drive == FIXED_DRIVE).then_some(plain))
}

fn in_apartment(path: &Path) -> io::Result<Recycle> {
    // SAFETY: a new thread; balanced below after every COM object is dropped.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(io::Error::other)?;
    let outcome = delete(path);
    // SAFETY: initialised above; `delete` has released its objects.
    unsafe { CoUninitialize() };
    outcome
}

fn delete(path: &Path) -> io::Result<Recycle> {
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    name.push(0);
    let refused = Arc::new(AtomicBool::new(false));
    let sink: IFileOperationProgressSink = Sink {
        refused: Arc::clone(&refused),
    }
    .into();
    // SAFETY: COM is initialised on this thread; the name is NUL-terminated and outlives the
    // call that reads it; the sink is a live COM object for as long as the operation.
    let performed = unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(io::Error::other)?;
        operation
            .SetOperationFlags(FOF_ALLOWUNDO | FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)
            .map_err(io::Error::other)?;
        let item: IShellItem =
            SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).map_err(io::Error::other)?;
        operation
            .DeleteItem(&item, &sink)
            .map_err(io::Error::other)?;
        operation.PerformOperations().and_then(|()| {
            let aborted = operation.GetAnyOperationsAborted()?;
            if aborted.as_bool() {
                Err(E_ABORT.into())
            } else {
                Ok(())
            }
        })
    };
    if refused.load(Ordering::SeqCst) {
        return Ok(Recycle::NotPossible);
    }
    performed.map_err(io::Error::other)?;
    Ok(Recycle::Recycled)
}

/// Stops a delete that would be permanent.
#[implement(IFileOperationProgressSink)]
struct Sink {
    refused: Arc<AtomicBool>,
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _item: Ref<IShellItem>) -> windows::core::Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.refused.store(true, Ordering::SeqCst);
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, _result: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> windows::core::Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
