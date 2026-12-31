//! The canvas, a running picking and guarded input.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use tt_core::Rgb;
use tt_win::focus::Target;
use tt_win::pins::probe::dpi_aware;
use tt_win::screen_pick::probe::{self, Canvas, Held};
use tt_win::screen_pick::{Cancel, Pick, PickEvent};
use tt_win::test_support::{DesktopSession, move_mouse, skip};
use tt_win::window_style::{Point, Rect, cursor_position};

pub const WAIT: Duration = Duration::from_secs(5);
/// Long enough for an event that should not come.
pub const QUIET: Duration = Duration::from_millis(300);

pub const AREA: Rect = Rect {
    x: 200,
    y: 200,
    width: 400,
    height: 300,
};
pub const BASE: Rgb = Rgb(31, 97, 173);
/// One pixel wide, at `LINE_AT`.
pub const LINE: Rgb = Rgb(211, 43, 89);
/// Ten pixels wide, starting ten pixels right of `LINE_AT`.
pub const BLOCK: Rgb = Rgb(61, 183, 7);
/// The screen position on the line.
pub const LINE_AT: Point = Point { x: 300, y: 300 };

pub const ENTER: u16 = 0x0D;
pub const ESC: u16 = 0x1B;
pub const SPACE: u16 = 0x20;

/// `None` means skip; the reason has been printed.
pub fn desktop() -> Option<DesktopSession> {
    dpi_aware();
    DesktopSession::acquire()
        .map_err(|e| skip(&e.to_string()))
        .ok()
}

/// A canvas in the foreground with the pointer on its line.
pub fn canvas(session: &DesktopSession) -> Canvas {
    let part = |x, width, color: Rgb| {
        let area = Rect {
            x,
            y: 0,
            width,
            height: AREA.height,
        };
        (area, (color.0, color.1, color.2))
    };
    let line = LINE_AT.x - AREA.x;
    let patches = [
        part(0, AREA.width, BASE),
        part(line, 1, LINE),
        part(line + 10, 10, BLOCK),
    ];
    let canvas = Canvas::open(AREA, &patches).expect("canvas");
    focus(canvas.id());
    move_mouse(session, LINE_AT).expect("move");
    assert!(wait_until(|| cursor_position().ok() == Some(LINE_AT)));
    canvas
}

pub fn focus(window: isize) {
    let target = Target::from_window(window).expect("window");
    let took = target.activate() || {
        // A move by nothing counts as input, which allows the activation.
        probe::wheel(0);
        target.activate()
    };
    assert!(took, "the test window did not get the foreground");
}

pub fn in_front(window: isize) -> bool {
    Target::from_window(window).is_some_and(|t| t.is_foreground())
}

pub fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() >= WAIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Each event with the number of overlays that existed when it was sent.
pub struct Run {
    pub pick: Pick,
    pub events: Receiver<(PickEvent, usize)>,
}

pub fn start() -> Run {
    let (sender, events) = mpsc::channel();
    let pick = Pick::start(move |event| {
        // The receiver is gone when the test has ended.
        let _ = sender.send((event, probe::overlays().len()));
    })
    .expect("pick");
    Run { pick, events }
}

impl Run {
    pub fn next(&self) -> (PickEvent, usize) {
        self.events.recv_timeout(WAIT).expect("a pick event")
    }

    /// Takes `Ready` and the first `Moved`, and returns the overlay in front.
    pub fn ready(&self) -> isize {
        let (PickEvent::Ready { overlay }, _) = self.next() else {
            panic!("expected Ready");
        };
        let (moved, _) = self.next();
        assert!(matches!(moved, PickEvent::Moved { .. }), "{moved:?}");
        assert!(in_front(overlay), "the overlay is not in front");
        overlay
    }

    /// The next event that is not a `Moved`.
    pub fn outcome(&self) -> (PickEvent, usize) {
        loop {
            let next = self.next();
            if !matches!(next.0, PickEvent::Moved { .. }) {
                return next;
            }
        }
    }

    /// Waits for the final event and checks that nothing is left or follows.
    pub fn ended(&self) -> PickEvent {
        let (event, overlays) = self.outcome();
        assert_eq!(overlays, 0, "overlays left at {event:?}");
        assert!(probe::overlays().is_empty());
        // The thread drops the sender right after the final event.
        assert_eq!(
            self.events.recv_timeout(WAIT).map(|e| e.0).err(),
            Some(mpsc::RecvTimeoutError::Disconnected)
        );
        event
    }

    pub fn cancelled(&self, why: Cancel) {
        let event = self.ended();
        assert!(
            matches!(event, PickEvent::Cancelled(c) if c == why),
            "{event:?}"
        );
    }

    pub fn picked(&self, at: Point, color: Rgb) {
        let event = self.ended();
        assert!(
            matches!(event, PickEvent::Picked { at: a, color: c } if a == at && c == color),
            "{event:?}"
        );
    }

    pub fn quiet(&self) {
        if let Ok((event, _)) = self.events.recv_timeout(QUIET) {
            panic!("unexpected {event:?}");
        }
    }
}

/// Presses a key while an overlay is verified to be in front.
pub fn press(session: &DesktopSession, window: isize, vk: u16) -> Held {
    session.check_user_idle().expect("idle");
    assert!(in_front(window), "not in front");
    Held::press(vk)
}

pub fn tap(session: &DesktopSession, window: isize, vk: u16) {
    drop(press(session, window, vk));
}

pub fn button(session: &DesktopSession, window: isize, right: bool, down: bool) {
    session.check_user_idle().expect("idle");
    assert!(in_front(window), "not in front");
    probe::mouse_button(right, down);
}
