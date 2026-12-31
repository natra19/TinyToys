//! The Windows open and save dialogs, each on its own apartment thread so that the event loop
//! keeps running while one is up.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, FDEOR_DEFAULT, FDESVR_DEFAULT,
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileDialog, IFileDialogEvents, IFileDialogEvents_Impl, IShellItem,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, PCWSTR, Ref, implement};

use crate::OsError;
use crate::atomic_file::{self, Existing};
use crate::handle::{hwnd, wide};

/// One entry of the file type list, for example `JSON` and `*.json;*.jsonc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub pattern: String,
}

/// What the dialog starts with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// The first one is selected.
    pub filters: Vec<Filter>,
    /// Suggested name; empty for none.
    pub file_name: String,
    /// Appended to a typed name without one, without the dot; empty for none.
    pub default_extension: String,
}

#[derive(Debug, thiserror::Error)]
pub enum DialogError {
    #[error("couldn't start the dialog thread")]
    Thread(#[source] io::Error),
    #[error("the file dialog failed")]
    Windows(#[from] OsError),
}

/// The file the user chose to save to. Only the save dialog makes one, so that an existing file
/// is replaced only after the dialog asked.
#[derive(Debug)]
pub struct SaveTarget {
    path: PathBuf,
    existing: Existing,
}

impl SaveTarget {
    fn new(path: PathBuf, confirmed: &[PathBuf]) -> Self {
        let existing = if confirmed.contains(&path) {
            Existing::Replace
        } else {
            Existing::Keep
        };
        Self { path, existing }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes atomically, see [`atomic_file::write`]. Fails if a file appeared at the path
    /// without the dialog asking about it. Blocks: call it on a worker thread.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        atomic_file::write(&self.path, bytes, self.existing)
    }
}

#[derive(Default)]
struct State {
    /// The dialog's thread, only while its dialog is up: Windows reuses the ids of ended
    /// threads.
    thread: Mutex<Option<u32>>,
    closed: AtomicBool,
}

impl State {
    /// Runs `show` on the dialog's thread `id`, which [`State::while_up`] then knows.
    fn up<T>(&self, id: u32, show: impl FnOnce() -> T) -> T {
        *lock(&self.thread) = Some(id);
        let shown = show();
        *lock(&self.thread) = None;
        shown
    }

    /// Runs `run` with the thread of the dialog that is up; the thread cannot end meanwhile.
    fn while_up(&self, run: impl FnOnce(u32)) {
        let thread = lock(&self.thread);
        if let Some(id) = *thread {
            run(id);
        }
    }

    /// Runs `cancel` if [`Dialog::close`] was called, however early.
    fn cancel_if_closed(&self, cancel: impl FnOnce()) {
        if self.closed.load(Ordering::SeqCst) {
            cancel();
        }
    }
}

/// A dialog that is up. Dropping it leaves the dialog open. There is nothing to join: waiting
/// for the thread from the owner's thread would deadlock.
pub struct Dialog(Arc<State>);

impl Dialog {
    /// Cancels the dialog; its callback still runs, with `None`.
    pub fn close(&self) {
        self.0.closed.store(true, Ordering::SeqCst);
        self.0.while_up(|thread| {
            // SAFETY: the callback matches WNDENUMPROC and uses no data.
            let _ = unsafe { EnumThreadWindows(thread, Some(post_close), LPARAM(0)) };
        });
    }
}

unsafe extern "system" fn post_close(window: HWND, _: LPARAM) -> BOOL {
    // SAFETY: any window handle may be passed to these; posting fails harmlessly.
    unsafe {
        if is_ours(window) && IsWindowVisible(window).as_bool() {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    true.into()
}

fn is_ours(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: any window handle may be passed; `process` is a valid place for the id.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        process == GetCurrentProcessId()
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Open,
    Folder,
    Save,
}

/// Shows the open dialog over `owner` (0 for none). `done` runs on the dialog's thread; `None`
/// means the user cancelled.
pub fn open(
    owner: isize,
    request: Request,
    done: impl FnOnce(Result<Option<PathBuf>, DialogError>) + Send + 'static,
) -> Result<Dialog, DialogError> {
    spawn(Kind::Open, owner, request, move |chosen| {
        done(chosen.map(|chosen| chosen.map(|(path, _)| path)));
    })
}

/// Shows the folder picker over `owner`. Like [`open`].
pub fn open_folder(
    owner: isize,
    done: impl FnOnce(Result<Option<PathBuf>, DialogError>) + Send + 'static,
) -> Result<Dialog, DialogError> {
    spawn(Kind::Folder, owner, Request::default(), move |chosen| {
        done(chosen.map(|chosen| chosen.map(|(path, _)| path)));
    })
}

/// Shows the save dialog, which asks before replacing a file. Like [`open`].
pub fn save(
    owner: isize,
    request: Request,
    done: impl FnOnce(Result<Option<SaveTarget>, DialogError>) + Send + 'static,
) -> Result<Dialog, DialogError> {
    spawn(Kind::Save, owner, request, move |chosen| {
        done(
            chosen.map(|chosen| chosen.map(|(path, confirmed)| SaveTarget::new(path, &confirmed))),
        );
    })
}

/// The chosen path, and the paths the dialog asked about replacing.
type Chosen = Result<Option<(PathBuf, Vec<PathBuf>)>, DialogError>;

fn spawn(
    kind: Kind,
    owner: isize,
    request: Request,
    done: impl FnOnce(Chosen) + Send + 'static,
) -> Result<Dialog, DialogError> {
    let state = Arc::new(State::default());
    let shared = Arc::clone(&state);
    thread::Builder::new()
        .name("file-dialog".to_owned())
        .spawn(move || {
            let chosen = in_apartment(|| show(kind, owner, &request, &shared));
            done(chosen.map_err(DialogError::from));
        })
        .map_err(DialogError::Thread)?;
    Ok(Dialog(state))
}

/// Runs `run` in a single-threaded apartment, which the shell dialogs need.
fn in_apartment<T>(run: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
    // SAFETY: balanced by CoUninitialize below; `run` releases its objects before returning.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
    let result = run();
    // SAFETY: initialised above on this thread.
    unsafe { CoUninitialize() };
    result
}

fn show(
    kind: Kind,
    owner: isize,
    request: &Request,
    state: &Arc<State>,
) -> windows::core::Result<Option<(PathBuf, Vec<PathBuf>)>> {
    let dialog = create(kind, request)?;
    let confirmed = Arc::new(Mutex::new(Vec::new()));
    let events: IFileDialogEvents = Events {
        confirmed: Arc::clone(&confirmed),
        state: Arc::clone(state),
    }
    .into();
    // SAFETY: the dialog holds its own reference to `events` until Unadvise.
    let cookie = unsafe { dialog.Advise(&events) }?;
    // SAFETY: no preconditions.
    let thread = unsafe { GetCurrentThreadId() };
    let shown = state.up(thread, || {
        if state.closed.load(Ordering::SeqCst) {
            return Err(ERROR_CANCELLED.to_hresult().into());
        }
        // SAFETY: `owner` is a window handle or null; a stale one makes Show fail.
        unsafe { dialog.Show((owner != 0).then(|| hwnd(owner))) }
    });
    // SAFETY: the cookie is the one Advise returned. Nothing to do on failure.
    let _ = unsafe { dialog.Unadvise(cookie) };
    match shown {
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
        other => other?,
    }
    // SAFETY: valid after a successful Show.
    let path = path_of(&unsafe { dialog.GetResult() }?)?;
    let confirmed = lock(&confirmed).clone();
    Ok(Some((path, confirmed)))
}

/// A configured dialog, not yet shown.
fn create(kind: Kind, request: &Request) -> windows::core::Result<IFileDialog> {
    let class = match kind {
        Kind::Open | Kind::Folder => &FileOpenDialog,
        Kind::Save => &FileSaveDialog,
    };
    // SAFETY: the class is a system one and IFileDialog is its base interface.
    let dialog: IFileDialog = unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER) }?;
    let extra = match kind {
        Kind::Open => FOS_FILEMUSTEXIST,
        Kind::Folder => FOS_PICKFOLDERS,
        Kind::Save => FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN,
    };
    let texts: Vec<(Vec<u16>, Vec<u16>)> = request
        .filters
        .iter()
        .map(|filter| (wide(&filter.name), wide(&filter.pattern)))
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = texts
        .iter()
        .map(|(name, pattern)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        })
        .collect();
    let file_name = wide(&request.file_name);
    let extension = wide(&request.default_extension);
    // SAFETY: every string is NUL-terminated and outlives the calls, which copy them.
    unsafe {
        let options = dialog.GetOptions()?;
        // Opened and saved files are not remembered.
        let always =
            FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT;
        dialog.SetOptions(options | always | extra)?;
        if !specs.is_empty() {
            dialog.SetFileTypes(&specs)?;
            // 1-based
            dialog.SetFileTypeIndex(1)?;
        }
        if !request.file_name.is_empty() {
            dialog.SetFileName(PCWSTR(file_name.as_ptr()))?;
        }
        if !request.default_extension.is_empty() {
            dialog.SetDefaultExtension(PCWSTR(extension.as_ptr()))?;
        }
    }
    Ok(dialog)
}

fn path_of(item: &IShellItem) -> windows::core::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;

    // SAFETY: on success the result is a NUL-terminated string that this function owns.
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }?;
    // SAFETY: NUL-terminated and not freed yet.
    let path = std::ffi::OsString::from_wide(unsafe { name.as_wide() });
    // SAFETY: allocated by the shell for the caller to free, and not used again.
    unsafe { CoTaskMemFree(Some(name.0.cast_const().cast())) };
    Ok(path.into())
}

/// Records the files the dialog asks about replacing, and closes a dialog that [`Dialog::close`]
/// missed because its window did not exist yet.
#[implement(IFileDialogEvents)]
struct Events {
    confirmed: Arc<Mutex<Vec<PathBuf>>>,
    state: Arc<State>,
}

impl Events_Impl {
    fn close_if_asked(&self, dialog: Ref<IFileDialog>) {
        if let Some(dialog) = dialog.as_ref() {
            self.state.cancel_if_closed(|| {
                // SAFETY: called from an event of this dialog, where Close is allowed. On
                // failure the dialog stays up for the user.
                let _ = unsafe { dialog.Close(ERROR_CANCELLED.to_hresult()) };
            });
        }
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        item: Ref<IShellItem>,
    ) -> windows::core::Result<FDE_OVERWRITE_RESPONSE> {
        if let Some(item) = item.as_ref() {
            let path = path_of(item)?;
            lock(&self.confirmed).push(path);
        }
        // the dialog asks as usual
        Ok(FDEOR_DEFAULT)
    }

    fn OnFileOk(&self, _: Ref<IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnFolderChanging(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnFolderChange(&self, dialog: Ref<IFileDialog>) -> windows::core::Result<()> {
        self.close_if_asked(dialog);
        Ok(())
    }

    fn OnSelectionChange(&self, dialog: Ref<IFileDialog>) -> windows::core::Result<()> {
        self.close_if_asked(dialog);
        Ok(())
    }

    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }

    fn OnTypeChange(&self, dialog: Ref<IFileDialog>) -> windows::core::Result<()> {
        self.close_if_asked(dialog);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
