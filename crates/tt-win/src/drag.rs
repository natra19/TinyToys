//! Dragging a saved picture out of one of our windows, as a file (`CF_HDROP`), copy only.
//!
//! The drag runs on a single-threaded apartment thread of its own, so a slow target does not
//! hold the event loop. The shell makes the data object and the drop source. The files a drag
//! may need are in [`temp`].

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists,
    SHDoDragDrop, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, SM_SWAPBUTTON,
};
use windows::core::PCWSTR;

use crate::OsError;
use crate::handle::{hwnd, wide};

pub mod temp;

#[derive(Debug, thiserror::Error)]
pub enum DragError {
    #[error("another drag is running")]
    Running,
    #[error("couldn't start the drag thread")]
    Thread(#[source] io::Error),
    /// The mouse button was let go before the drag could start.
    #[error("the mouse button is no longer down")]
    Released,
    #[error("the drag failed")]
    Windows(#[from] OsError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// A target took a copy. It may still be reading the file.
    Copied,
    /// Cancelled, or nothing there took it.
    Nothing,
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Lets the next drag start, also after a panic.
struct Running;

impl Running {
    fn claim() -> Option<Self> {
        (!RUNNING.swap(true, Ordering::SeqCst)).then_some(Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Starts dragging the file at the absolute `path`. Call it while the primary button is down on
/// our window `source`; that window's thread shares its input with the drag thread for the
/// length of the drag. `done` runs on the drag thread.
pub fn start(
    path: PathBuf,
    source: isize,
    done: impl FnOnce(Result<Dropped, DragError>) + Send + 'static,
) -> Result<(), DragError> {
    start_many(vec![path], source, done)
}

/// As [`start`], for one file or several, which may lie in different folders.
pub fn start_many(
    paths: Vec<PathBuf>,
    source: isize,
    done: impl FnOnce(Result<Dropped, DragError>) + Send + 'static,
) -> Result<(), DragError> {
    let running = Running::claim().ok_or(DragError::Running)?;
    thread::Builder::new()
        .name("capture-drag".to_owned())
        .spawn(move || {
            let outcome = in_ole(|| drag(&paths, source));
            drop(running);
            done(outcome);
        })
        .map_err(DragError::Thread)?;
    Ok(())
}

/// Runs `run` in a single-threaded apartment with OLE, which drag and drop needs.
fn in_ole<T>(run: impl FnOnce() -> Result<T, DragError>) -> Result<T, DragError> {
    // SAFETY: balanced by OleUninitialize below; `run` releases its objects before returning.
    unsafe { OleInitialize(None) }?;
    let result = run();
    // SAFETY: initialised above on this thread.
    unsafe { OleUninitialize() };
    result
}

/// The shell's data object for a file; it offers `CF_HDROP` among others.
fn data_object(path: &Path) -> Result<IDataObject, OsError> {
    let text = wide(&path.to_string_lossy());
    // SAFETY: the string is NUL-terminated and outlives the call.
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(PCWSTR(text.as_ptr()), None::<&IBindCtx>) }?;
    // SAFETY: a documented handler id of shell items.
    unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }
}

/// The shell's data object for several files, given as their full item lists under the desktop.
fn many_data_object(paths: &[PathBuf]) -> Result<IDataObject, OsError> {
    let mut lists = Lists(Vec::with_capacity(paths.len()));
    for path in paths {
        let text = wide(&path.to_string_lossy());
        let mut list = std::ptr::null_mut();
        // SAFETY: the string is NUL-terminated; the list is freed by `Lists`.
        unsafe {
            SHParseDisplayName(PCWSTR(text.as_ptr()), None::<&IBindCtx>, &mut list, 0, None)
        }?;
        lists.0.push(list.cast_const());
    }
    // SAFETY: every list is valid until `lists` is dropped; the array keeps copies.
    let items = unsafe { SHCreateShellItemArrayFromIDLists(&lists.0) }?;
    // SAFETY: a documented handler id of shell item arrays.
    unsafe { items.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }
}

/// Item lists from the shell, freed when dropped.
struct Lists(Vec<*const ITEMIDLIST>);

impl Drop for Lists {
    fn drop(&mut self) {
        for &list in &self.0 {
            // SAFETY: allocated by `SHParseDisplayName` and not used again.
            unsafe { CoTaskMemFree(Some(list.cast())) };
        }
    }
}

fn drag(paths: &[PathBuf], source: isize) -> Result<Dropped, DragError> {
    let data = match paths {
        [path] => data_object(path)?,
        _ => many_data_object(paths)?,
    };
    let _shared = SharedInput::with_thread_of(source);
    // With the button up, the drag would drop at once on whatever is under the pointer.
    if !primary_button_down() {
        return Err(DragError::Released);
    }
    // SAFETY: the data object lives through the call; no owner window and the default drop
    // source. The call runs its own message loop until the button is let go or Esc.
    let effect = unsafe { SHDoDragDrop(None, &data, None, DROPEFFECT_COPY) }?;
    Ok(if effect.0 & DROPEFFECT_COPY.0 != 0 {
        Dropped::Copied
    } else {
        Dropped::Nothing
    })
}

fn primary_button_down() -> bool {
    // SAFETY: no preconditions.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let key = if swapped { VK_RBUTTON } else { VK_LBUTTON };
    // SAFETY: no preconditions.
    let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
    state < 0
}

/// Input shared between this thread and the one that owns the pressed window, so that the drag
/// sees the button and can capture the mouse.
struct SharedInput(Option<(u32, u32)>);

impl SharedInput {
    fn with_thread_of(window: isize) -> Self {
        let mut message = MSG::default();
        // SAFETY: only makes sure this thread has a message queue, which attaching needs.
        let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
        // SAFETY: any window handle may be passed; 0 comes back for a stale one.
        let other = unsafe { GetWindowThreadProcessId(hwnd(window), None) };
        // SAFETY: no preconditions.
        let this = unsafe { GetCurrentThreadId() };
        // SAFETY: two thread ids; detached in `Drop`.
        let attached = other != 0
            && other != this
            && unsafe { AttachThreadInput(this, other, true) }.as_bool();
        Self(attached.then_some((this, other)))
    }
}

impl Drop for SharedInput {
    fn drop(&mut self) {
        if let Some((this, other)) = self.0 {
            // SAFETY: attached by this value. Fails harmlessly if the other thread ended.
            let _ = unsafe { AttachThreadInput(this, other, false) };
        }
    }
}

#[cfg(test)]
mod tests;
