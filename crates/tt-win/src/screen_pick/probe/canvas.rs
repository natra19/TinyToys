//! A topmost window of known solid colours on its own thread, which counts the
//! input that reaches it.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOW,
    SetWindowLongPtrW, ShowWindow, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::window_style::Rect;

/// A rectangle of one colour, relative to the canvas.
pub type Patch = (Rect, (u8, u8, u8));

#[derive(Default)]
struct State {
    patches: Vec<Patch>,
    keys: AtomicUsize,
    buttons: AtomicUsize,
    menus: AtomicUsize,
}

pub struct Canvas {
    window: isize,
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

fn paint(window: HWND, state: &State) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: inside WM_PAINT of our window; every brush is deleted after use.
    unsafe {
        let dc = BeginPaint(window, &mut paint);
        for &(area, (r, g, b)) in &state.patches {
            let color = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
            let brush = CreateSolidBrush(COLORREF(color));
            let area = RECT {
                left: area.x,
                top: area.y,
                right: area.x + area.width,
                bottom: area.y + area.height,
            };
            FillRect(dc, &area, brush);
            let _ = DeleteObject(brush.into());
        }
        let _ = EndPaint(window, &paint);
    }
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the slot holds null or the state the window's thread keeps alive.
    let state = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const State).as_ref() };
    if let Some(state) = state {
        match message {
            WM_PAINT => {
                paint(window, state);
                return LRESULT(0);
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                // Modifiers pressed before the picking started are expected here.
                if !matches!(w.0, 0x10..=0x12 | 0x5B) {
                    state.keys.fetch_add(1, SeqCst);
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => {
                state.buttons.fetch_add(1, SeqCst);
            }
            WM_CONTEXTMENU => {
                state.menus.fetch_add(1, SeqCst);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    if message == WM_DESTROY {
        // SAFETY: ends this thread's loop.
        unsafe { PostQuitMessage(0) };
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn create(area: Rect, state: &State) -> windows::core::Result<HWND> {
    // SAFETY: the class strings are static; `state` outlives the window.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: w!("TinyToys_TestCanvas"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("TinyToys_TestCanvas"),
            w!("tt-canvas"),
            WS_POPUP,
            area.x,
            area.y,
            area.width,
            area.height,
            None,
            None,
            Some(instance),
            None,
        )?;
        SetWindowLongPtrW(window, GWLP_USERDATA, std::ptr::from_ref(state) as isize);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = UpdateWindow(window);
        Ok(window)
    }
}

impl Canvas {
    pub fn open(area: Rect, patches: &[Patch]) -> Result<Self, String> {
        let state = Arc::new(State {
            patches: patches.to_vec(),
            ..State::default()
        });
        let shared = Arc::clone(&state);
        let (sender, receiver) = mpsc::channel();
        let thread = thread::spawn(move || {
            let window = create(area, &shared).map(|w| w.0 as isize);
            let failed = window.is_err();
            let _ = sender.send(window.map_err(|e| e.to_string()));
            let mut message = MSG::default();
            // SAFETY: a standard message loop.
            while !failed && unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                // SAFETY: the message was just filled.
                unsafe { DispatchMessageW(&message) };
            }
        });
        let window = receiver.recv().map_err(|e| e.to_string())??;
        Ok(Self {
            window,
            state,
            thread: Some(thread),
        })
    }

    pub fn id(&self) -> isize {
        self.window
    }

    /// Key, mouse button and context menu messages that reached the window.
    pub fn received(&self) -> (usize, usize, usize) {
        let s = &self.state;
        (
            s.keys.load(SeqCst),
            s.buttons.load(SeqCst),
            s.menus.load(SeqCst),
        )
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        let window = crate::handle::hwnd(self.window);
        // DefWindowProc destroys on WM_CLOSE, which the procedure forwards to it.
        // SAFETY: a message without pointers to our own window.
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
