//! Where the content is scrolled to: UI Automation's scroll pattern, else a standard scroll
//! bar. Read on a thread of its own, so that a hung target never holds up the capture.

use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tt_core::capture::Point;
use tt_core::capture::stitch::Extent;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationScrollPattern, UIA_ScrollPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_STYLE, GetAncestor, GetClientRect, GetParent, GetScrollInfo, GetWindowLongPtrW,
    SB_VERT, SCROLLINFO, SIF_ALL, WS_VSCROLL, WindowFromPoint,
};
use windows::core::Interface;

use crate::grab::DpiAware;

/// Longest the capture waits for a position, and UI Automation for the target.
const ANSWER_WAIT: Duration = Duration::from_millis(200);
/// Longest the end of a capture waits for the reading thread.
const END_WAIT: Duration = Duration::from_secs(1);
/// How far up from the element at the region a scrolling one is looked for.
const DEPTH: usize = 32;

pub(super) struct Positions {
    ask: Option<SyncSender<()>>,
    answers: Receiver<Option<Extent>>,
    ended: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    /// A question is still unanswered.
    waiting: bool,
}

impl Positions {
    /// `None` when no thread could be had; the capture then goes on without a position.
    pub(super) fn start(window: isize, at: Point) -> Option<Self> {
        let (ask, asked) = mpsc::sync_channel::<()>(1);
        let (answer, answers) = mpsc::sync_channel(1);
        let (end, ended) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("tt-scroll-position".into())
            .spawn(move || {
                serve(window, at, &asked, &answer);
                // The receiver may be gone already.
                let _ = end.send(());
            })
            .ok()?;
        Some(Self {
            ask: Some(ask),
            answers,
            ended,
            thread: Some(thread),
            waiting: false,
        })
    }

    pub(super) fn read(&mut self) -> Option<Extent> {
        // A late answer belongs to an earlier frame and is thrown away.
        if self.waiting {
            self.answers.try_recv().ok()?;
            self.waiting = false;
        }
        self.ask.as_ref()?.try_send(()).ok()?;
        match self.answers.recv_timeout(ANSWER_WAIT) {
            Ok(extent) => extent,
            Err(_) => {
                self.waiting = true;
                None
            }
        }
    }
}

impl Drop for Positions {
    fn drop(&mut self) {
        self.ask = None;
        match (self.ended.recv_timeout(END_WAIT), self.thread.take()) {
            (Err(mpsc::RecvTimeoutError::Timeout), _) => {
                tracing::warn!("the scroll position thread is still waiting for its target");
            }
            (_, Some(thread)) => {
                // A panic there only loses the positions.
                let _ = thread.join();
            }
            (_, None) => {}
        }
    }
}

/// Initialised COM, released on drop.
struct Com;

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the successful `CoInitializeEx` of this thread.
        unsafe { CoUninitialize() };
    }
}

fn serve(window: isize, at: Point, asked: &Receiver<()>, answer: &SyncSender<Option<Extent>>) {
    let _dpi = DpiAware::enter();
    // SAFETY: balanced by `Com`, which is dropped after every object below.
    let _com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .is_ok()
        .then_some(Com);
    let at = POINT { x: at.x, y: at.y };
    let mut source = None;
    while asked.recv().is_ok() {
        // Found at the first question, so that a slow target delays only the answers.
        let source = source.get_or_insert_with(|| Found::at(window, at));
        if answer.send(source.read()).is_err() {
            break;
        }
    }
}

enum Found {
    Automation(IUIAutomationScrollPattern, u32),
    Bar(HWND),
    Nothing,
}

impl Found {
    fn at(window: isize, at: POINT) -> Self {
        match automation(at) {
            Ok(Some((pattern, height))) => Self::Automation(pattern, height),
            _ => bar(window, at).map_or(Self::Nothing, Self::Bar),
        }
    }

    fn read(&self) -> Option<Extent> {
        match self {
            Self::Automation(pattern, height) => {
                // SAFETY: calls on a live interface; the client bounds them in time.
                let (percent, view) = unsafe {
                    (
                        pattern.CurrentVerticalScrollPercent().ok()?,
                        pattern.CurrentVerticalViewSize().ok()?,
                    )
                };
                Extent::from_percent(percent, view, *height)
            }
            Self::Bar(window) => of_bar(*window),
            Self::Nothing => None,
        }
    }
}

/// The scroll pattern of the element at `at` or of the nearest one above it, and its height.
fn automation(at: POINT) -> windows::core::Result<Option<(IUIAutomationScrollPattern, u32)>> {
    // SAFETY: COM is initialised on this thread.
    let client: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
    let limits: IUIAutomation2 = client.cast()?;
    let millis = ANSWER_WAIT.as_millis() as u32;
    // SAFETY: plain values on a live interface.
    unsafe {
        limits.SetConnectionTimeout(millis)?;
        limits.SetTransactionTimeout(millis)?;
    }
    // SAFETY: a plain point; every object is checked by its result.
    let (mut element, walker) =
        unsafe { (client.ElementFromPoint(at)?, client.ControlViewWalker()?) };
    for _ in 0..DEPTH {
        // SAFETY: calls on a live element.
        let pattern = unsafe {
            element.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
        };
        if let Ok(pattern) = pattern
            // SAFETY: a live interface.
            && unsafe { pattern.CurrentVerticallyScrollable() }?.as_bool()
        {
            // SAFETY: a live element.
            let area = unsafe { element.CurrentBoundingRectangle() }?;
            let height = u32::try_from(area.bottom - area.top).unwrap_or(0);
            return Ok((height > 0).then_some((pattern, height)));
        }
        // SAFETY: a live element and walker; the top has no parent, which ends the search.
        element = unsafe { walker.GetParentElement(&element) }?;
    }
    Ok(None)
}

/// The window at `at`, or the nearest parent inside `window`, with a usable scroll bar.
fn bar(window: isize, at: POINT) -> Option<HWND> {
    // SAFETY: a plain value.
    let mut current = unsafe { WindowFromPoint(at) };
    // SAFETY: any handle value may be queried.
    if unsafe { GetAncestor(current, GA_ROOT) }.0 as isize != window {
        return None;
    }
    for _ in 0..DEPTH {
        // SAFETY: as above.
        let style = unsafe { GetWindowLongPtrW(current, GWL_STYLE) };
        if style & WS_VSCROLL.0 as isize != 0 && of_bar(current).is_some() {
            return Some(current);
        }
        if current.0 as isize == window {
            break;
        }
        // SAFETY: as above.
        current = unsafe { GetParent(current) }.ok()?;
    }
    None
}

fn of_bar(window: HWND) -> Option<Extent> {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    let mut client = RECT::default();
    // SAFETY: valid out pointers with the size set. A window's own scroll bar is read
    // without sending it a message, so a hung one cannot block.
    unsafe {
        GetScrollInfo(window, SB_VERT, &mut info).ok()?;
        GetClientRect(window, &mut client).ok()?;
    }
    extent_of(info.nPos, info.nMin, info.nMax, info.nPage, client.bottom)
}

/// A scroll bar in its own units; `None` when there is nothing to scroll.
pub(super) fn extent_of(
    position: i32,
    min: i32,
    max: i32,
    page: u32,
    height: i32,
) -> Option<Extent> {
    let total = f64::from(max) - f64::from(min) + 1.0;
    let view = f64::from(page);
    let height = u32::try_from(height).ok().filter(|&h| h > 0)?;
    (page > 0 && total > view).then(|| Extent {
        position: f64::from(position) - f64::from(min),
        view,
        total,
        viewport_px: height,
    })
}
