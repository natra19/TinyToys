//! The engine's part of a scrolling capture, and the capture on the real machine.

use tt_core::capture::Rect;

use super::engine::{Engine, Env, notice_of};
use crate::flow::{Failure, Monitor};
use crate::scroll::{self, Capture, Message, Next, Session, Started, Thumbnails};

/// What is left of the frozen screen when its overlay goes: where to capture.
pub(crate) struct Area {
    pub region: Rect,
    pub monitors: Vec<Monitor>,
}

impl<E: Env> Engine<E> {
    pub(crate) fn in_scrolling(&self) -> bool {
        self.pending.is_some() || self.scrolling.is_some()
    }

    pub(crate) fn scroll_message(&mut self, capture: u64, message: Message) {
        if capture != self.capture {
            return;
        }
        if matches!(message, Message::Start) {
            self.begin_scrolling();
            return;
        }
        // On the stack while it runs: a panic drops it, with its thread and its windows.
        let Some(mut session) = self.scrolling.take() else {
            return;
        };
        match session.handle(message, self.env.now()) {
            Next::Stay => self.scrolling = Some(session),
            Next::Close => {
                drop(session);
                self.end();
            }
            Next::Output {
                shot,
                finish,
                notice,
            } => {
                // Gone before the output shows anything.
                drop(session);
                self.end();
                if let Some(notice) = notice {
                    self.env.notice(&notice);
                }
                self.output().finish(*shot, finish);
            }
            Next::Again => {
                drop(session);
                self.end();
                self.start_scrolling_mode();
            }
            Next::Fail(failure) => {
                drop(session);
                self.end();
                self.env.notice(notice_of(failure));
            }
        }
    }

    fn begin_scrolling(&mut self) {
        if !crate::SCROLLING_CAPTURE {
            self.pending = None;
            return;
        }
        let Some(Area { region, monitors }) = self.pending.take() else {
            return;
        };
        match self.env.scroll(self.capture, region) {
            Ok(started) => {
                let view = self.env.scroll_view(self.capture);
                self.scrolling = Some(Session::new(started, view, region, monitors));
            }
            Err(why) => {
                self.end();
                self.env.notice(why);
            }
        }
    }
}

/// The capture and the thread of its small picture.
struct Running {
    capture: tt_win::scroll::ScrollCapture,
    small: Thumbnails,
}

impl Capture for Running {
    fn done(&self) {
        self.capture.done();
    }

    fn scroll(&self) {
        self.capture.scroll();
    }

    fn stop_scrolling(&self) {
        self.capture.stop_scrolling();
    }

    fn preview(&self, rows: u32) {
        self.small.rows(rows);
    }
}

/// The small picture's size at 100 %.
const SMALL: (u32, u32) = (112, 192);

fn elevated(region: Rect) -> bool {
    use tt_win::window_at::{Picked, window_at};
    let x = region.origin.x.saturating_add_unsigned(region.width / 2);
    let y = region.origin.y.saturating_add_unsigned(region.height / 2);
    match window_at(x, y) {
        Picked::Window { window, .. } => {
            tt_win::focus::Target::from_window(window).is_some_and(|t| t.is_above_us())
        }
        Picked::Ghost | Picked::Nothing => false,
    }
}

/// Reports come on the capture's thread; they are queued for the UI thread.
fn post(run: u64, capture: u64, message: Message) {
    // Fails only once the event loop is gone, when nothing is left to show.
    drop(slint::invoke_from_event_loop(move || {
        super::deliver_scroll(run, capture, message);
    }));
}

pub(super) fn start(
    run: u64,
    capture: u64,
    region: Rect,
    monitors: &[Monitor],
) -> Result<Started, &'static str> {
    use tt_win::scroll::{Request, ScrollCapture, StartError};
    let elevated = elevated(region);
    let request = Request {
        region,
        window: None,
    };
    let started = ScrollCapture::start(request, move |report| {
        post(run, capture, Message::Report(Box::new(report)));
    })
    .map_err(|error| {
        tracing::warn!(%error, "no scrolling capture");
        match error {
            StartError::TooShort => scroll::TOO_SHORT,
            StartError::NoTarget => "There is no window to capture there.",
            StartError::Thread(_) => notice_of(Failure::Overlay),
        }
    })?;
    let percent = monitors
        .iter()
        .find(|m| m.bounds.intersect(region).is_some())
        .map_or(100, Monitor::percent);
    let size = |length| tt_core::capture::geometry::scale_px(length, percent);
    let small = Thumbnails::start(region, (size(SMALL.0), size(SMALL.1)), move |picture| {
        post(run, capture, Message::Thumbnail(picture));
    });
    Ok(Started {
        capture: Box::new(Running {
            capture: started,
            small,
        }),
        elevated,
    })
}
