use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use tt_win::pins::{BorderStyle, PinEvent, Pins, probe};
use tt_win::test_support::{DesktopSession, EditKind, TestWindow, WindowOptions, skip};
use tt_win::window_style::{Rect, move_window};

pub const WAIT: Duration = Duration::from_secs(5);
pub const STYLE: BorderStyle = BorderStyle {
    show: true,
    color: (220, 40, 40),
    thickness: 4,
};

/// `None` means skip; the reason has been printed.
pub fn desktop() -> Option<DesktopSession> {
    probe::dpi_aware();
    DesktopSession::acquire()
        .map_err(|e| skip(&e.to_string()))
        .ok()
}

pub fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() >= WAIT {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

pub struct Window {
    pub test: TestWindow,
    pub id: isize,
}

impl Window {
    pub fn open(options: WindowOptions, at: Rect) -> Self {
        let test = TestWindow::open(EditKind::Edit, options).expect("test window");
        let id = test.target().expect("target").id();
        move_window(id, at).expect("move");
        Self { test, id }
    }

    pub fn at(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::open(WindowOptions::default(), rect(x, y, width, height))
    }
}

pub fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub struct Session {
    pub pins: Pins,
    pub events: Receiver<PinEvent>,
}

pub fn start(style: BorderStyle) -> Session {
    let (sender, events) = mpsc::channel();
    let pins = Pins::start(style, move |event| {
        // The receiver is gone when the test has ended.
        let _ = sender.send(event);
    })
    .expect("pins");
    Session { pins, events }
}

impl Session {
    pub fn next(&self) -> PinEvent {
        self.events.recv_timeout(WAIT).expect("a pin event")
    }

    pub fn pin(&self, window: isize) {
        self.pins.pin(window);
        let event = self.next();
        assert!(
            matches!(&event, PinEvent::Pinned { window: w, border: true, title }
                if *w == window && title.starts_with("tt-")),
            "{event:?}"
        );
    }

    /// The one border window.
    pub fn border(&self) -> isize {
        let borders = probe::borders();
        assert_eq!(borders.len(), 1, "one border expected");
        borders[0]
    }
}

/// Where the border of `window` belongs when it is not maximised.
pub fn outside(window: isize, logical: u32) -> Rect {
    let t = ((logical * probe::dpi(window) + 48) / 96) as i32;
    let frame = probe::frame(window);
    rect(
        frame.x - t,
        frame.y - t,
        frame.width + 2 * t,
        frame.height + 2 * t,
    )
}
