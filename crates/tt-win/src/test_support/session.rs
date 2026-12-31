//! Exclusive use of the desktop, and noticing when a person comes back.

use std::marker::PhantomData;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, LPARAM, LRESULT, WAIT_ABANDONED, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
    OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP, LLMHF_INJECTED, MSG,
    MSLLHOOKSTRUCT, SetWindowsHookExW, WH_KEYBOARD_LL, WH_MOUSE_LL,
};
use windows::core::w;

use super::backstop::Backstop;
use super::helper::OwnWindow;
use super::keys::{forget_pressed, release_pressed};

use crate::handle::OwnedHandle;
use crate::input::{Modifiers, held_modifiers, wait_modifiers_released};

const LOCK_WAIT: Duration = Duration::from_secs(15 * 60);
const REQUIRED_IDLE: Duration = Duration::from_secs(60);
const MODIFIER_WAIT: Duration = Duration::from_secs(10);

/// Tick of the last event that was not injected; 0 if none was seen.
static LAST_REAL: AtomicU64 = AtomicU64::new(0);
/// Tick at which the current session started.
static SESSION_START: AtomicU64 = AtomicU64::new(0);
/// Tick of the last real input known when the hooks went in; also marks success.
static HOOKS: OnceLock<Option<u64>> = OnceLock::new();

/// Real input was seen since the current session started.
pub(crate) fn real_input_in_session() -> bool {
    LAST_REAL.load(SeqCst) >= SESSION_START.load(SeqCst)
}

fn now() -> u64 {
    // SAFETY: no preconditions.
    unsafe { GetTickCount64() }
}

/// Virtual key whose next injected key-up the hook swallows; 0 for none.
static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);

/// Makes the session's hook swallow the next injected release of `vk`, as another
/// program's hook might. Left and right modifier keys count as the generic one.
pub fn swallow_next_key_up(vk: u16) {
    swallow_next_key_up_unseen(vk, Duration::ZERO);
}

/// How long the key state is hidden once the release was swallowed, in ms.
static HIDE_FOR: AtomicU64 = AtomicU64::new(0);
/// Tick until which the key state is hidden.
static HIDDEN_UNTIL: AtomicU64 = AtomicU64::new(0);

/// Like [`swallow_next_key_up`], and every key reads as up for `hidden` afterwards: what
/// an elevated window does that comes to the front between press and release.
pub fn swallow_next_key_up_unseen(vk: u16, hidden: Duration) {
    HIDE_FOR.store(hidden.as_millis() as u64, SeqCst);
    SWALLOW_UP.store(u32::from(vk), SeqCst);
}

pub(crate) fn key_state_hidden() -> bool {
    now() < HIDDEN_UNTIL.load(SeqCst)
}

fn generic_key(vk: u32) -> u32 {
    match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        other => other,
    }
}

// Only the injected flag is looked at (and the key code while a test asks for a
// swallowed release); nothing about the event is kept.
unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL, lParam points to a KBDLLHOOKSTRUCT.
        let key = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        if key.flags.0 & LLKHF_INJECTED.0 == 0 {
            LAST_REAL.store(now(), SeqCst);
        } else if key.flags.0 & LLKHF_UP.0 != 0
            && SWALLOW_UP
                .compare_exchange(generic_key(key.vkCode), 0, SeqCst, SeqCst)
                .is_ok()
        {
            HIDDEN_UNTIL.store(now() + HIDE_FOR.load(SeqCst), SeqCst);
            return LRESULT(1);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, w, l) }
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_MOUSE_LL, lParam points to a MSLLHOOKSTRUCT.
        let mouse = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        if mouse.flags & LLMHF_INJECTED == 0 {
            LAST_REAL.store(now(), SeqCst);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Runs the hooks on their own thread for the rest of the process.
fn install_hooks() -> Option<u64> {
    let baseline = now().saturating_sub(system_idle().as_millis() as u64);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        // SAFETY: the callbacks are plain functions; the hooks live as long as this
        // thread, which only pumps messages.
        unsafe {
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0);
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
            let _ = sender.send(keys.is_ok() && mouse.is_ok());
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {}
        }
    });
    (receiver.recv_timeout(Duration::from_secs(2)) == Ok(true)).then_some(baseline)
}

/// Time since any input, injected included.
fn system_idle() -> Duration {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` has its size set.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return Duration::ZERO;
    }
    // SAFETY: no preconditions.
    let ticks = unsafe { GetTickCount() }.wrapping_sub(info.dwTime);
    Duration::from_millis(u64::from(ticks))
}

/// True when the input desktop is the normal one: not locked, no secure desktop.
fn desktop_unlocked() -> bool {
    // SAFETY: the desktop handle is closed before returning; the buffer size is passed.
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let mut name = [0u16; 64];
        let result = GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        );
        let _ = CloseDesktop(desktop);
        let length = name.iter().position(|&c| c == 0).unwrap_or(0);
        result.is_ok() && String::from_utf16_lossy(&name[..length]) == "Default"
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the desktop is locked or not available")]
    Locked,
    #[error("another test kept the desktop for too long")]
    Busy,
    #[error("a person is using the machine")]
    UserActive,
    #[error("modifier keys are down before the test: {0:?}")]
    ModifiersHeld(Modifiers),
    #[error("no own window could take the foreground to read the modifier state")]
    Unverifiable,
    #[error("could not watch for user input")]
    NoHooks,
    #[error("desktop session: {0}")]
    Os(#[from] windows::core::Error),
}

/// The named mutex, held by this thread.
struct DesktopLock(OwnedHandle);

impl Drop for DesktopLock {
    fn drop(&mut self) {
        // SAFETY: owned by this thread since `acquire`.
        let _ = unsafe { ReleaseMutex(self.0.0) };
    }
}

/// Holds the machine-wide desktop lock. Not `Send`: a mutex belongs to a thread.
pub struct DesktopSession {
    // Closed before the lock is given up.
    _backstop: Backstop,
    _lock: DesktopLock,
    started: u64,
    _thread: PhantomData<*const ()>,
}

impl DesktopSession {
    /// Waits for the lock, then until nobody has used the machine for 60 s.
    pub fn acquire() -> Result<Self, SessionError> {
        let start = Instant::now();
        // SAFETY: a static name; the handle is owned by the result.
        let mutex = OwnedHandle(unsafe {
            CreateMutexW(None, false, w!("Global\\TinyToys.DesktopSession"))
        }?);
        // SAFETY: a valid mutex handle.
        let wait = unsafe { WaitForSingleObject(mutex.0, LOCK_WAIT.as_millis() as u32) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            return Err(SessionError::Busy);
        }
        let lock = DesktopLock(mutex);
        if !desktop_unlocked() {
            return Err(SessionError::Locked);
        }
        let baseline = HOOKS
            .get_or_init(install_hooks)
            .ok_or(SessionError::NoHooks)?;
        loop {
            let idle = now().saturating_sub(LAST_REAL.load(SeqCst).max(baseline));
            if idle >= REQUIRED_IDLE.as_millis() as u64 {
                break;
            }
            if start.elapsed() >= LOCK_WAIT {
                return Err(SessionError::UserActive);
            }
            thread::sleep(Duration::from_millis(500));
        }
        let started = now();
        SESSION_START.store(started, SeqCst);
        forget_pressed();
        let backstop = Backstop::open().map_err(|_| SessionError::Unverifiable)?;
        with_readable_keys(|| {
            let start = Instant::now();
            while held_modifiers().any() {
                if start.elapsed() >= MODIFIER_WAIT {
                    return Err(SessionError::ModifiersHeld(held_modifiers()));
                }
                thread::sleep(Duration::from_millis(100));
            }
            Ok(())
        })??;
        Ok(Self {
            _backstop: backstop,
            _lock: lock,
            started,
            _thread: PhantomData,
        })
    }

    /// Fails once real input was seen since the session started, or the desktop locked.
    pub fn check_user_idle(&self) -> Result<(), SessionError> {
        check(self.started)?;
        Ok(())
    }
}

fn check(since: u64) -> Result<(), SessionError> {
    if LAST_REAL.load(SeqCst) >= since {
        Err(SessionError::UserActive)
    } else if !desktop_unlocked() {
        Err(SessionError::Locked)
    } else {
        Ok(())
    }
}

/// Runs `read` with a window of this process in front: the key state reads "up"
/// while an elevated window has the foreground.
fn with_readable_keys<T>(read: impl FnOnce() -> T) -> Result<T, SessionError> {
    let window = OwnWindow::open().map_err(|_| SessionError::Unverifiable)?;
    if !window.focus() {
        return Err(SessionError::Unverifiable);
    }
    Ok(read())
}

/// Releases what the tests pressed and describes anything left down.
fn stuck_at_end() -> Option<String> {
    let found = with_readable_keys(|| {
        // The last releases may still be on their way.
        let _ = wait_modifiers_released(Duration::from_millis(500));
        let held = held_modifiers();
        if held.any() && !real_input_in_session() {
            release_pressed(held);
        }
        held
    });
    match found {
        Err(error) => Some(format!("modifier state not checked: {error}")),
        Ok(held) if held.any() => Some(format!("modifiers were left down: {held:?}")),
        Ok(_) => None,
    }
}

impl Drop for DesktopSession {
    fn drop(&mut self) {
        // Runs before the lock field is dropped.
        let problem = stuck_at_end();
        let Some(problem) = problem else { return };
        // A second panic would abort and skip the remaining clean-up.
        if thread::panicking() || real_input_in_session() {
            super::skip(&problem);
        } else {
            panic!("{problem}");
        }
    }
}
