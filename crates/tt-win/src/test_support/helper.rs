//! The helper process: test windows, a clipboard holder, a delayed source.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::SetClipboardData;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, GWLP_WNDPROC, GetMessageW, MSG, PM_REMOVE,
    PeekMessageW, PostThreadMessageW, RegisterClassW, SW_MINIMIZE, SW_RESTORE, SendMessageW,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR,
    WM_COPY, WM_CUT, WM_KEYDOWN, WM_QUIT, WM_RENDERFORMAT, WM_SETFOCUS, WNDCLASSW, WNDPROC,
    WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

use crate::clipboard::{self, format::UNICODE_TEXT, open_for_helper};
use crate::handle::wide;

pub(crate) const ENV: &str = "TT_TEST_HELPER";
pub(crate) const READY: &str = "TT-READY";
const EM_GETSEL: u32 = 0x00B0;
const EM_EXLIMITTEXT: u32 = 0x0435;
const EM_REPLACESEL: u32 = 0x00C2;

#[derive(Default)]
struct Behaviour {
    edit: isize,
    original: isize,
    slow_paste: Duration,
    /// Render delay of a delayed copy or delayed source; `None` renders never.
    render: Option<Duration>,
    delayed_copy: bool,
    pending: Vec<u16>,
}

thread_local! {
    static BEHAVIOUR: RefCell<Behaviour> = RefCell::default();
}

pub(crate) fn dispatch_pending() {
    let mut message = MSG::default();
    // SAFETY: a standard message loop on the calling thread.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Puts the excluded-from-history marker and, if given, the data on the clipboard;
/// `None` promises the text through delayed rendering.
fn offer_text(owner: HWND, text: Option<&[u16]>) {
    let Ok(clip) = open_for_helper(owner) else {
        // To the test it looks like a chord that never arrived.
        let _ = writeln!(std::io::stderr(), "helper: clipboard busy, nothing copied");
        return;
    };
    let bytes = text.map(|t| {
        t.iter()
            .chain(&[0])
            .flat_map(|u| u.to_le_bytes())
            .collect::<Vec<u8>>()
    });
    let _ = clip.empty();
    match bytes {
        Some(bytes) => drop(clip.set(UNICODE_TEXT, &bytes)),
        // SAFETY: a null handle announces delayed rendering by the owner window.
        None => drop(unsafe { SetClipboardData(UNICODE_TEXT, None) }),
    }
    // Exclusion keeps it out of the history; the own-write marker with "not
    // private" keeps it readable as ordinary content.
    for name in [
        "ExcludeClipboardContentFromMonitorProcessing",
        clipboard::OWN_WRITE,
    ] {
        let _ = clip.set(clipboard::register_format(name), &[0; 4]);
    }
}

fn selection(edit: HWND) -> Vec<u16> {
    let (mut start, mut end) = (0u32, 0u32);
    // SAFETY: EM_GETSEL writes two u32; WM_GETTEXT is bounded by the buffer.
    unsafe {
        let pointers = (
            WPARAM(&raw mut start as usize),
            LPARAM(&raw mut end as isize),
        );
        SendMessageW(edit, EM_GETSEL, Some(pointers.0), Some(pointers.1));
    }
    let text = super::window::window_text(edit.0 as isize);
    let units: Vec<u16> = text.encode_utf16().collect();
    // RichEdit counts a closing paragraph mark that the text does not have.
    let end = (end as usize).min(units.len());
    units
        .get(start as usize..end)
        .map(<[u16]>::to_vec)
        .unwrap_or_default()
}

/// Every way a control copies, taken over so that no copy reaches the history:
/// `Some(true)` for a cut.
fn copy_request(message: u32, w: WPARAM) -> Option<bool> {
    // SAFETY: no preconditions.
    let ctrl = unsafe { GetKeyState(0x11) } < 0;
    match (message, w.0) {
        (WM_COPY, _) => Some(false),
        (WM_CUT, _) => Some(true),
        // C and Insert copy, X cuts.
        (WM_KEYDOWN, 0x43 | 0x2D) if ctrl => Some(false),
        (WM_KEYDOWN, 0x58) if ctrl => Some(true),
        _ => None,
    }
}

fn copy_selection(edit: HWND, delayed: bool) {
    let selected = selection(edit);
    if selected.is_empty() {
        return;
    }
    offer_text(edit, (!delayed).then_some(selected.as_slice()));
    BEHAVIOUR.with_borrow_mut(|b| b.pending = selected);
}

unsafe extern "system" fn edit_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (original, slow_paste, delayed_copy) =
        BEHAVIOUR.with_borrow(|b| (b.original, b.slow_paste, b.delayed_copy));
    if message == WM_KEYDOWN && w.0 == usize::from(b'V') {
        thread::sleep(slow_paste);
    }
    if let Some(cut) = copy_request(message, w) {
        copy_selection(hwnd, delayed_copy);
        if cut {
            // SAFETY: replacing the selection with a static empty string.
            unsafe {
                SendMessageW(
                    hwnd,
                    EM_REPLACESEL,
                    None,
                    Some(LPARAM(w!("").as_ptr() as isize)),
                );
            }
        }
        return LRESULT(0);
    }
    // The character a copy or cut chord also produces: the control must not act on it.
    if message == WM_CHAR && matches!(w.0, 3 | 0x18) {
        return LRESULT(0);
    }
    if message == WM_RENDERFORMAT {
        render();
        return LRESULT(0);
    }
    // SAFETY: the stored value is the previous window procedure of this control.
    unsafe {
        let original: WNDPROC = std::mem::transmute::<isize, WNDPROC>(original);
        CallWindowProcW(original, hwnd, message, w, l)
    }
}

fn render() {
    let (delay, text) = BEHAVIOUR.with_borrow(|b| (b.render, b.pending.clone()));
    // Never rendering means never answering: sleep until the process is killed.
    thread::sleep(delay.unwrap_or(Duration::from_secs(600)));
    let bytes: Vec<u8> = text
        .iter()
        .chain(&[0])
        .flat_map(|u| u.to_le_bytes())
        .collect();
    if let Ok(block) = clipboard::global::Block::new(&bytes) {
        let handle = windows::Win32::Foundation::HANDLE(block.0.0);
        // SAFETY: inside WM_RENDERFORMAT the clipboard is already open for us.
        if unsafe { SetClipboardData(UNICODE_TEXT, Some(handle)) }.is_ok() {
            std::mem::forget(block);
        }
    }
}

unsafe extern "system" fn frame_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_SETFOCUS {
        let edit = BEHAVIOUR.with_borrow(|b| b.edit);
        // SAFETY: the child belongs to this thread.
        let _ = unsafe { SetFocus(Some(crate::handle::hwnd(edit))) };
        return LRESULT(0);
    }
    if message == WM_RENDERFORMAT {
        render();
        return LRESULT(0);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

fn create_frame(title: &str, visible: bool) -> windows::core::Result<HWND> {
    let title = wide(title);
    // SAFETY: the class strings are static and the title outlives the call.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(frame_proc),
            hInstance: instance,
            lpszClassName: w!("TinyToys_TestFrame"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(6 as *mut _),
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = if visible {
            WS_OVERLAPPEDWINDOW | WS_VISIBLE
        } else {
            WS_OVERLAPPEDWINDOW
        };
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TinyToys_TestFrame"),
            PCWSTR(title.as_ptr()),
            style,
            120,
            120,
            640,
            360,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

fn create_edit(frame: HWND, rich: bool) -> windows::core::Result<HWND> {
    // SAFETY: static class names; the DLL registers the RichEdit class and stays loaded.
    unsafe {
        let class = if rich {
            LoadLibraryW(w!("Msftedit.dll"))?;
            w!("RICHEDIT50W")
        } else {
            w!("EDIT")
        };
        let style = WS_CHILD
            | WS_VISIBLE
            | WS_VSCROLL
            | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32);
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            None,
            style,
            0,
            0,
            620,
            320,
            Some(frame),
            None,
            None,
            None,
        )?;
        // Raise the default 32 KB limit.
        SendMessageW(edit, EM_EXLIMITTEXT, Some(WPARAM(0)), Some(LPARAM(1 << 24)));
        Ok(edit)
    }
}

/// Dispatches this thread's messages until `WM_QUIT`.
pub(super) fn pump_until_quit() {
    let mut message = MSG::default();
    // SAFETY: a standard message loop.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn pump_until_parent_ends() {
    // SAFETY: no preconditions.
    let thread_id = unsafe { GetCurrentThreadId() };
    thread::spawn(move || {
        // The parent closing our input (or dying) ends the process.
        let mut sink = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut sink);
        // SAFETY: posting without pointers.
        let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    });
    pump_until_quit();
}

fn ready(frame: isize, edit: isize) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{READY} {frame} {edit}");
    let _ = out.flush();
}

fn millis(value: &str) -> Duration {
    Duration::from_millis(value.parse().unwrap_or(0))
}

/// `edit|rich <slow paste ms> <delayed copy ms|->`, `hold <ms>` or `delayed <ms|never>`.
fn serve(spec: &str) -> windows::core::Result<()> {
    let words: Vec<&str> = spec.split(' ').collect();
    match words.as_slice() {
        [kind @ ("edit" | "rich"), slow, copy] => {
            let frame = create_frame(&format!("tt-test-{}", std::process::id()), true)?;
            let edit = create_edit(frame, *kind == "rich")?;
            BEHAVIOUR.with_borrow_mut(|b| {
                b.edit = edit.0 as isize;
                b.slow_paste = millis(slow);
                b.delayed_copy = *copy != "-";
                b.render = Some(millis(copy));
                // SAFETY: `edit_proc` forwards to the procedure it replaces.
                b.original = unsafe {
                    SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize)
                };
            });
            // SAFETY: the child belongs to this thread.
            let _ = unsafe { SetFocus(Some(edit)) };
            ready(frame.0 as isize, edit.0 as isize);
            pump_until_parent_ends();
        }
        ["hold", time] => {
            let frame = create_frame("tt-test-holder", false)?;
            let held = open_for_helper(frame);
            if held.is_ok() {
                ready(frame.0 as isize, 0);
                thread::sleep(millis(time));
            }
        }
        ["delayed", time] => {
            let frame = create_frame("tt-test-delayed", false)?;
            BEHAVIOUR.with_borrow_mut(|b| {
                b.render = (*time != "never").then(|| millis(time));
                b.pending = "TT-MARK delayed".encode_utf16().collect();
            });
            offer_text(frame, None);
            ready(frame.0 as isize, 0);
            pump_until_parent_ends();
        }
        _ => {}
    }
    Ok(())
}

/// Runs as a helper if this process was started as one; otherwise returns at once.
pub fn serve_if_helper() {
    if let Ok(spec) = std::env::var(ENV)
        && let Err(error) = serve(&spec)
    {
        let _ = writeln!(std::io::stderr(), "helper failed: {error}");
    }
}

/// A visible window of the calling process, for calls that need focus.
pub struct OwnWindow {
    frame: HWND,
}

impl OwnWindow {
    pub fn open() -> Result<Self, String> {
        let title = format!("tt-own-{}", std::process::id());
        let frame = create_frame(&title, true).map_err(|e| e.to_string())?;
        dispatch_pending();
        Ok(Self { frame })
    }

    pub fn target(&self) -> Result<crate::focus::Target, String> {
        crate::focus::Target::from_window(self.frame.0 as isize).ok_or_else(|| "no window".into())
    }

    /// Brings the window to the front.
    pub fn focus(&self) -> bool {
        let Ok(target) = self.target() else {
            return false;
        };
        if !target.activate() {
            // An elevated window in front refuses both `SetForegroundWindow` and
            // injected input; restoring a minimised window still activates it.
            // SAFETY: our own window on this thread.
            unsafe {
                let _ = ShowWindow(self.frame, SW_MINIMIZE);
                let _ = ShowWindow(self.frame, SW_RESTORE);
            }
        }
        // The window is on this thread, so activation only completes while its
        // messages are dispatched.
        super::pump_until(Duration::from_secs(3), || {
            if target.is_foreground() || target.activate() {
                return true;
            }
            super::input::nudge();
            false
        })
    }
}

impl Drop for OwnWindow {
    fn drop(&mut self) {
        // SAFETY: created by this value on this thread.
        let _ = unsafe { DestroyWindow(self.frame) };
    }
}
