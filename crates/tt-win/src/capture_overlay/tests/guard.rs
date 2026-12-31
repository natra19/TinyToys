//! The ways out, with hidden windows and posted messages. Nothing is shown and no input
//! is sent; the desktop tests at the end are ignored.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use tt_core::capture::{Picture, Point};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowTextW, IsWindow, IsWindowVisible, PostMessageW, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE,
    WM_DISPLAYCHANGE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
};

use super::super::{
    Appearance, Button, CaptureOverlay, CloseReason, Escape, Handles, Mode, OverlayEvent,
    ScreenImage, Selection, View,
};
use super::painting::rect;
use crate::grab::DpiAware;
use crate::handle::hwnd;

const WAIT: Duration = Duration::from_secs(5);
const ESC: usize = 0x1B;
/// The second bit from the top of a key message: it was down before.
const WAS_DOWN: isize = 1 << 30;

fn screens() -> Vec<ScreenImage> {
    [(0, 0, 96), (-200, -30, 144)]
        .into_iter()
        .map(|(x, y, dpi)| ScreenImage {
            origin: Point { x, y },
            dpi,
            picture: Picture::new(200, 100, vec![90; 200 * 100 * 4]).expect("size"),
        })
        .collect()
}

struct Run {
    overlay: CaptureOverlay,
    events: Receiver<OverlayEvent>,
    window: isize,
}

fn start(mode: Mode, screens: Vec<ScreenImage>) -> (CaptureOverlay, Receiver<OverlayEvent>) {
    let (send, events) = mpsc::channel();
    let overlay = CaptureOverlay::start(screens, Appearance::Light, mode, move |event| {
        let _ = send.send(event);
    })
    .expect("thread");
    (overlay, events)
}

fn open(mode: Mode) -> Run {
    let (overlay, events) = start(mode, screens());
    let Ok(OverlayEvent::Ready { window }) = events.recv_timeout(WAIT) else {
        panic!("not ready");
    };
    Run {
        overlay,
        events,
        window,
    }
}

fn post(window: isize, message: u32, w: usize, l: isize) {
    // Windows rescales the position in a mouse message from a DPI unaware sender.
    let _aware = DpiAware::enter();
    // SAFETY: messages without pointers.
    unsafe { PostMessageW(Some(hwnd(window)), message, WPARAM(w), LPARAM(l)) }.expect("post");
}

fn exists(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsWindow(Some(hwnd(window))) }.as_bool()
}

impl Run {
    fn next(&self) -> OverlayEvent {
        self.events.recv_timeout(WAIT).expect("an event")
    }

    /// The reason of the final event; the windows must be gone by then.
    fn closed(&self) -> CloseReason {
        loop {
            if let OverlayEvent::Closed(reason) = self.next() {
                assert!(!exists(self.window), "a window is left");
                assert!(self.events.recv_timeout(WAIT).is_err(), "not the last");
                return reason;
            }
        }
    }

    fn escape(&self) {
        post(self.window, WM_KEYDOWN, ESC, 1);
        post(self.window, WM_KEYUP, ESC, 1);
    }

    fn wait_for_key_up(&self) {
        while !matches!(self.next(), OverlayEvent::KeyUp { .. }) {}
    }
}

#[test]
fn hidden_test_windows_are_never_visible() {
    let run = open(Mode::Hidden);
    // SAFETY: any handle value may be queried.
    assert!(!unsafe { IsWindowVisible(hwnd(run.window)) }.as_bool());
}

#[test]
fn every_outside_event_removes_the_overlay() {
    let cases = [
        (WM_CLOSE, 0, CloseReason::Escape),
        (WM_DISPLAYCHANGE, 0, CloseReason::DisplayChanged),
        (
            WM_WTSSESSION_CHANGE,
            WTS_SESSION_LOCK as usize,
            CloseReason::Locked,
        ),
        (WM_ACTIVATE, WA_INACTIVE as usize, CloseReason::FocusLost),
    ];
    for (message, w, reason) in cases {
        let run = open(Mode::Hidden);
        post(run.window, message, w, 0);
        assert_eq!(run.closed(), reason);
    }
}

#[test]
fn escape_needs_no_help() {
    let run = open(Mode::Hidden);
    // A key already down when the overlay appeared does nothing.
    post(run.window, WM_KEYDOWN, ESC, WAS_DOWN);
    post(run.window, WM_KEYUP, ESC, 1);
    run.escape();
    assert_eq!(run.closed(), CloseReason::Escape);
}

#[test]
fn a_caller_that_stops_answering_does_not_keep_the_screen() {
    let run = open(Mode::Hidden);
    run.overlay.set_view(View {
        escape: Escape::Reported,
        ..View::default()
    });
    // Let the view arrive before the key.
    std::thread::sleep(Duration::from_millis(100));
    let pressed = Instant::now();
    run.escape();
    assert_eq!(run.closed(), CloseReason::Escape);
    assert!(pressed.elapsed() >= Duration::from_secs(2));
}

#[test]
fn an_answered_escape_keeps_the_overlay() {
    let run = open(Mode::Hidden);
    let view = View {
        escape: Escape::Reported,
        ..View::default()
    };
    run.overlay.set_view(view.clone());
    std::thread::sleep(Duration::from_millis(100));
    run.escape();
    run.wait_for_key_up();
    run.overlay.set_view(view);
    let silence = run.events.recv_timeout(Duration::from_millis(2500));
    assert!(silence.is_err(), "{silence:?}");
    assert!(exists(run.window));
}

#[test]
fn pointer_events_are_physical_desktop_pixels() {
    let run = open(Mode::Hidden);
    // The window at the origin or the one at -200, -30: ask through the move itself.
    let packed = |x: i16, y: i16| (isize::from(y) << 16) | (x as u16 as isize);
    post(run.window, WM_MOUSEMOVE, 0, packed(-3, 5));
    let OverlayEvent::Moved { at: moved, .. } = run.next() else {
        panic!("no move");
    };
    post(run.window, WM_LBUTTONDOWN, 1, packed(10, 10));
    let OverlayEvent::Pressed {
        button, at, clicks, ..
    } = run.next()
    else {
        panic!("no press");
    };
    assert_eq!((button, clicks), (Button::Left, 1));
    assert_eq!((at.x - moved.x, at.y - moved.y), (13, 5));
    post(run.window, WM_LBUTTONUP, 0, packed(10, 10));
    // Windows adds a move of its own when a window takes the mouse. A release that was
    // overtaken by the loss of the mouse would arrive here as `DragLost`.
    let up = loop {
        match run.next() {
            OverlayEvent::Moved { .. } => {}
            other => break other,
        }
    };
    assert!(
        matches!(up, OverlayEvent::Released { at: up, .. } if up == at),
        "{up:?}"
    );
}

#[test]
fn the_selection_is_the_name_of_the_overlay() {
    let run = open(Mode::Hidden);
    run.overlay.set_view(View {
        selection: Some(Selection {
            rect: rect(-150, -10, 40, 30),
            handles: Handles::All,
        }),
        ..View::default()
    });
    let deadline = Instant::now() + WAIT;
    loop {
        let mut units = [0u16; 128];
        // SAFETY: the buffer is passed with its length.
        let length = unsafe { GetWindowTextW(hwnd(run.window), &mut units) };
        let name = String::from_utf16_lossy(&units[..length.max(0) as usize]);
        if name == "Selection 40 by 30 at -150, -10" {
            break;
        }
        assert!(Instant::now() < deadline, "{name}");
        std::thread::yield_now();
    }
}

#[test]
fn drop_and_close_remove_the_overlay() {
    let run = open(Mode::Hidden);
    run.overlay.close();
    assert_eq!(run.closed(), CloseReason::Asked);
    let Run {
        overlay,
        events,
        window,
    } = open(Mode::Hidden);
    drop(overlay);
    assert!(!exists(window), "drop returns after the release");
    assert_eq!(
        events.recv_timeout(WAIT),
        Ok(OverlayEvent::Closed(CloseReason::Asked))
    );
}

#[test]
fn a_panic_on_the_overlay_thread_removes_the_overlay() {
    let (send, events) = mpsc::channel();
    let overlay = CaptureOverlay::start(screens(), Appearance::Dark, Mode::Hidden, move |event| {
        let _ = send.send(event);
        assert!(
            !matches!(event, OverlayEvent::Moved { .. }),
            "injected panic"
        );
    })
    .expect("thread");
    let Ok(OverlayEvent::Ready { window }) = events.recv_timeout(WAIT) else {
        panic!("not ready");
    };
    post(window, WM_MOUSEMOVE, 0, 0);
    let run = Run {
        overlay,
        events,
        window,
    };
    assert_eq!(run.closed(), CloseReason::Failed);
}

#[test]
fn screens_that_cannot_be_shown_fail() {
    let (_overlay, events) = start(Mode::Hidden, Vec::new());
    assert_eq!(
        events.recv_timeout(WAIT),
        Ok(OverlayEvent::Closed(CloseReason::Failed))
    );
}

#[cfg(feature = "test-support")]
#[test]
#[ignore = "desktop: shows windows over the whole screen and takes the keyboard"]
fn shown_overlay_takes_the_keyboard_and_leaves_on_a_close_request() {
    let _session = crate::test_support::DesktopSession::acquire().expect("the desktop");
    let screens: Vec<ScreenImage> = crate::frozen::Frozen::take()
        .map(|frozen| {
            frozen
                .screens()
                .iter()
                .map(|s| ScreenImage {
                    origin: s.bounds.origin,
                    dpi: s.dpi,
                    picture: frozen.picture(s.bounds).expect("picture"),
                })
                .collect()
        })
        .expect("capture");
    let (overlay, events) = start(Mode::Shown, screens);
    let Ok(OverlayEvent::Ready { window }) = events.recv_timeout(WAIT) else {
        panic!("not ready: locked desktop?");
    };
    assert!(crate::focus::Target::from_window(window).is_some_and(|t| t.is_foreground()));
    let run = Run {
        overlay,
        events,
        window,
    };
    post(run.window, WM_CLOSE, 0, 0);
    assert_eq!(run.closed(), CloseReason::Escape);
}

#[cfg(feature = "test-support")]
#[test]
#[ignore = "desktop: shows windows over the whole screen and takes the keyboard"]
fn a_companion_stays_above_and_keeps_the_overlay_and_an_unnamed_window_does_not() {
    use crate::test_support::{DesktopSession, OwnWindow, pump_until};
    use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow};

    let _session = DesktopSession::acquire().expect("the desktop");
    let run = open(Mode::Shown);
    let companion = OwnWindow::open().expect("window");
    let id = companion.target().expect("target").id();
    crate::window_style::set_topmost(id, true).expect("topmost");
    run.overlay.set_companions(vec![id]);
    assert!(companion.focus(), "companion not in front");
    let closed = || matches!(run.events.try_recv(), Ok(OverlayEvent::Closed(_)));
    assert!(!pump_until(Duration::from_secs(1), closed));

    // As a click on the overlay would: it takes the keyboard but stays below.
    let overlay = crate::focus::Target::from_window(run.window).expect("overlay");
    assert!(overlay.activate());
    let above = std::iter::successors(Some(hwnd(run.window)), |&w| {
        // SAFETY: any handle value may be queried.
        unsafe { GetWindow(w, GW_HWNDPREV) }.ok()
    });
    assert!(above.take(500).any(|w| w.0 as isize == id));

    run.overlay.set_companions(Vec::new());
    assert!(companion.focus());
    assert!(pump_until(Duration::from_secs(2), || matches!(
        run.events.try_recv(),
        Ok(OverlayEvent::Closed(CloseReason::FocusLost))
    )));
}
