use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tt_core::capture::scroll::{Gate, Sent};
use tt_core::capture::{Point, Rect};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetWindowRect, LB_ADDSTRING,
    LBS_NOINTEGRALHEIGHT, MSG, PM_REMOVE, PeekMessageW, SendMessageW, SetForegroundWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
    WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

use super::frames::picture;
use super::position::{Positions, extent_of};
use super::target::{permit, wheel_arrives};
use super::*;
use crate::handle::wide;

#[test]
fn makes_the_pixels_read_from_a_frame_opaque() {
    let shot = picture((0..8).collect(), 2, 1, None).unwrap();
    assert_eq!(shot.bgra(), [0, 1, 2, 255, 4, 5, 6, 255]);
    assert!(picture(vec![0; 4], 2, 1, None).is_none());
}

#[test]
fn tone_maps_the_pixels_of_an_hdr_frame() {
    // Half floats 1.0, 0.0, 0.0, 1.0: full red at a white level of 1.
    let data = [0x00, 0x3C, 0, 0, 0, 0, 0x00, 0x3C];
    let red = picture(data.to_vec(), 1, 1, Some(1.0)).unwrap();
    assert_eq!(red.bgra(), [0, 0, 255, 255]);
    assert!(picture(data[..4].to_vec(), 1, 1, Some(1.0)).is_none());
}

#[test]
fn a_key_at_the_last_look_pauses_and_does_not_stop() {
    assert_eq!(permit(Gate::Clear), Ok(Sent::Yes));
    assert_eq!(permit(Gate::Paused), Ok(Sent::Paused));
    let covered = Gate::Stop(ScrollStop::Covered);
    assert_eq!(permit(covered), Err(ScrollStop::Covered));
}

#[test]
fn the_wheel_follows_the_focus_unless_windows_routes_by_pointer() {
    assert!(wheel_arrives(2, false, false), "hovering scrolls");
    assert!(!wheel_arrives(0, false, false));
    assert!(!wheel_arrives(0, false, true));
    assert!(!wheel_arrives(1, false, false), "desktop program");
    assert!(wheel_arrives(1, false, true), "packaged app");
    assert!(wheel_arrives(0, true, false), "it has the keyboard");
}

#[test]
fn reads_a_scroll_bar_in_its_own_units() {
    let extent = extent_of(30, 10, 109, 20, 400).unwrap();
    assert_eq!(
        (
            extent.position,
            extent.view,
            extent.total,
            extent.viewport_px
        ),
        (20.0, 20.0, 100.0, 400)
    );
    assert!(extent_of(0, 0, 19, 20, 400).is_none(), "all visible");
    assert!(extent_of(0, 0, 100, 0, 400).is_none(), "no page size");
    assert!(extent_of(0, 0, 100, 20, 0).is_none(), "no height");
}

#[test]
fn refuses_a_low_region_before_looking_at_the_desktop() {
    let request = Request {
        region: Rect {
            origin: Point { x: 0, y: 0 },
            width: 500,
            height: 100,
        },
        window: None,
    };
    let started = ScrollCapture::start(request, |_| {});
    assert!(matches!(started, Err(StartError::TooShort)));
}

/// A list box of our own on a thread that pumps its messages until the sender is dropped.
/// Its process is this one, which [`ScrollCapture::start`] refuses, so the desktop parts are
/// used directly.
fn list_window() -> (isize, Rect, mpsc::Sender<()>, thread::JoinHandle<()>) {
    let (ready, window) = mpsc::channel();
    let (stop, stopped) = mpsc::channel::<()>();
    let thread = thread::spawn(move || {
        let _dpi = DpiAware::enter();
        let style =
            WINDOW_STYLE(WS_POPUP.0 | WS_VISIBLE.0 | WS_VSCROLL.0 | LBS_NOINTEGRALHEIGHT as u32);
        // SAFETY: a system class and static strings.
        let list = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_TOPMOST.0),
                w!("LISTBOX"),
                w!("TinyToys scroll test"),
                style,
                100,
                100,
                400,
                400,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        for row in 0..200 {
            let text = wide(&format!("row {row} {}", row * 7919 % 10_007));
            // SAFETY: the text is NUL-terminated and copied by the control.
            unsafe {
                SendMessageW(
                    list,
                    LB_ADDSTRING,
                    Some(WPARAM(0)),
                    Some(LPARAM(PCWSTR(text.as_ptr()).0 as isize)),
                )
            };
        }
        let mut rect = RECT::default();
        // SAFETY: our own window.
        unsafe {
            let _ = SetForegroundWindow(list);
            GetWindowRect(list, &mut rect).unwrap();
        }
        ready.send((list.0 as isize, rect)).unwrap();
        while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
            let mut message = MSG::default();
            // SAFETY: a valid message structure.
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        // SAFETY: our own window on its thread.
        unsafe { DestroyWindow(list) }.unwrap();
    });
    let (list, rect) = window.recv().unwrap();
    let region = Rect::from_edges(
        rect.left.into(),
        rect.top.into(),
        (rect.right - 30).into(),
        rect.bottom.into(),
    );
    (list, region, stop, thread)
}

#[test]
#[ignore = "needs the desktop"]
fn captures_and_reads_the_position_of_a_test_window() {
    let _dpi = DpiAware::enter();
    let (list, region, stop, thread) = list_window();
    let mut frames = super::frames::Frames::new(region);
    let picture = frames.next(Duration::from_secs(2)).unwrap().unwrap();
    assert_eq!(
        (picture.width(), picture.height()),
        (region.width, region.height)
    );
    let mut positions = Positions::start(list, middle(region)).unwrap();
    let start = Instant::now();
    let extent = loop {
        if let Some(extent) = positions.read() {
            break extent;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "no position");
    };
    assert!(extent.total > extent.view);
    drop(stop);
    thread.join().unwrap();
}
