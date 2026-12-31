//! The course of one scrolling capture: frames go to the [`Stitcher`], wheel steps go out, and
//! it ends for a stated reason. The desktop is a [`Desk`], so this is tested without one.

mod auto;

use std::time::Duration;

use super::picture::Picture;
use super::stitch::{
    Extent, Options, OutOfMemory, Reading, Refusal, Scrolling, Step, StitchError, Stitched,
    Stitcher, Wheel,
};
use auto::{Auto, Next, Seen};

/// Longest wait for a frame while the user scrolls; commands are looked at in between.
const IDLE_WAIT: Duration = Duration::from_millis(100);
/// The picture has settled when nothing changed for this long.
const QUIET: Duration = Duration::from_millis(100);
/// How long a wheel step may take to show any change.
const UNCHANGED_WAIT: Duration = Duration::from_millis(400);
/// A picture that never stops changing is taken as it is after this long.
const SETTLE_LIMIT: Duration = Duration::from_millis(1200);
/// Longest automatic scrolling.
pub const SCROLL_LIMIT: Duration = Duration::from_secs(600);

/// What the person asks for while a capture runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Keep the picture and end.
    Done,
    /// Drop the picture and end.
    Cancel,
    /// Scroll for me.
    Scroll,
    /// Stop scrolling; the capture goes on.
    StopScrolling,
    /// The session was locked or the PC is going to sleep: keep the picture and end.
    Lock,
}

/// Why automatic scrolling stopped or did not start. The capture goes on and the person can
/// scroll or finish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollStop {
    Requested,
    /// The person moved the mouse or pressed a button of it.
    PointerMoved,
    /// Another program came to the front.
    FocusLost,
    /// The target runs as administrator; Windows would drop the input.
    Elevated,
    /// Another window is over the middle of the region.
    Covered,
    /// Windows did not take the input.
    InputFailed,
    /// Windows sends the wheel to the window with the keyboard, which is not the target.
    WheelElsewhere,
    /// Nothing moved after three steps.
    NoMovement,
}

/// Why a capture ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Cancelled,
    /// Automatic scrolling reached the end of the content.
    EndReached,
    /// The longest picture, see [`Stitcher::max_height`].
    Full,
    /// Automatic scrolling found no match for [`auto::LOST_LIMIT`].
    LostMatch,
    /// [`SCROLL_LIMIT`].
    TimeLimit,
    /// The session was locked or the PC went to sleep.
    Locked,
    TargetClosed,
    /// The target window moved, was resized or minimized.
    TargetChanged,
    DisplayChanged,
    /// No more frames could be had.
    SourceFailed,
    /// A fault in the capture itself.
    Failed,
}

/// Whether a wheel step may be sent now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Clear,
    /// The person holds a key: wait.
    Paused,
    Stop(ScrollStop),
}

/// What became of a wheel step that did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Yes,
    /// The person pressed a key in this moment: nothing was sent.
    Paused,
}

/// Told while a capture runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// After the first frame and after every frame that changed anything told here.
    Progress {
        rows: u32,
        max_rows: u32,
        /// `Some` while the match is lost.
        lost: Option<Refusal>,
        /// Places to look at noted so far.
        marks: u32,
        /// Warnings raised so far.
        warnings: u32,
    },
    ScrollingStarted,
    ScrollingStopped(ScrollStop),
    /// Automatic scrolling waits because a key is held, or goes on again.
    Paused(bool),
}

/// The result of a capture.
#[derive(Debug)]
pub struct Outcome {
    pub end: End,
    /// `None` after [`End::Cancelled`] and when no frame was ever had.
    pub stitched: Option<Result<Stitched, OutOfMemory>>,
}

/// The screen, the target and the person, as a capture sees them.
pub trait Desk {
    /// Time since any fixed moment of this capture.
    fn now(&self) -> Duration;
    /// The newest picture that differs from the one returned before, waiting at most `wait`.
    /// The first call returns the picture as it is. `Err` ends the capture.
    fn frame(&mut self, wait: Duration) -> Result<Option<Picture>, End>;
    /// Where the content is, if something can tell. Must not block for long.
    fn extent(&mut self) -> Option<Extent>;
    fn command(&mut self) -> Option<Command>;
    /// Looked at right before every wheel step.
    fn gate(&mut self) -> Gate;
    /// Turns the wheel by `delta` (120 is a notch, positive scrolls down).
    fn wheel(&mut self, delta: i32) -> Result<Sent, ScrollStop>;
}

/// Runs one capture to its end. `margin` is [`Options::margin`].
pub fn run(
    desk: &mut dyn Desk,
    margin: u32,
    on_event: &mut dyn FnMut(Event),
) -> Result<Outcome, StitchError> {
    let first = match desk.frame(SETTLE_LIMIT) {
        Ok(Some(picture)) => picture,
        Ok(None) => return Ok(nothing(End::SourceFailed)),
        Err(end) => return Ok(nothing(end)),
    };
    let reading = Reading {
        at: desk.now(),
        extent: desk.extent(),
        wheel: Some(Wheel { notches: 0.0 }),
    };
    let height = first.height();
    let options = Options {
        scrolling: Scrolling::Manual,
        margin,
    };
    let mut capture = Capture {
        stitcher: Stitcher::new(first, reading, options)?,
        height,
        sent: 0,
        lost: None,
        auto: None,
        paused: false,
        on_event,
    };
    capture.report();
    let end = capture.course(desk);
    let stitched = (end != End::Cancelled).then(|| capture.stitcher.finish());
    Ok(Outcome { end, stitched })
}

fn nothing(end: End) -> Outcome {
    Outcome {
        end,
        stitched: None,
    }
}

/// What the frames of one look did.
#[derive(Default)]
struct Looked {
    rows: u32,
    changed: bool,
}

struct Capture<'a> {
    stitcher: Stitcher,
    /// Height of every frame, which sizes the wheel steps.
    height: u32,
    /// Wheel movement sent since the start.
    sent: i64,
    lost: Option<Refusal>,
    auto: Option<Auto>,
    paused: bool,
    on_event: &'a mut dyn FnMut(Event),
}

impl Capture<'_> {
    fn course(&mut self, desk: &mut dyn Desk) -> End {
        loop {
            let result = match desk.command() {
                Some(Command::Done) => return End::Done,
                Some(Command::Lock) => return End::Locked,
                Some(Command::Cancel) => return End::Cancelled,
                Some(Command::Scroll) => self.start_scrolling(desk),
                Some(Command::StopScrolling) => {
                    self.stop_scrolling(ScrollStop::Requested);
                    Ok(())
                }
                None if self.auto.is_some() => self.scroll_step(desk),
                None => self.look(desk, IDLE_WAIT).map(drop),
            };
            if let Err(end) = result {
                return end;
            }
        }
    }

    fn start_scrolling(&mut self, desk: &mut dyn Desk) -> Result<(), End> {
        if self.auto.is_some() {
            return Ok(());
        }
        if let Gate::Stop(reason) = desk.gate() {
            (self.on_event)(Event::ScrollingStopped(reason));
            return Ok(());
        }
        let wheel = self.wheel_now();
        self.stitcher.set_scrolling(Scrolling::Automatic, wheel);
        self.auto = Some(Auto::new(desk.now()));
        (self.on_event)(Event::ScrollingStarted);
        Ok(())
    }

    fn stop_scrolling(&mut self, reason: ScrollStop) {
        if self.auto.take().is_some() {
            self.paused = false;
            let wheel = self.wheel_now();
            self.stitcher.set_scrolling(Scrolling::Manual, wheel);
            (self.on_event)(Event::ScrollingStopped(reason));
        }
    }

    /// One wheel step, the frames until the picture settles, and what follows from them.
    fn scroll_step(&mut self, desk: &mut dyn Desk) -> Result<(), End> {
        match desk.gate() {
            Gate::Clear => {}
            Gate::Paused => return self.wait(desk),
            Gate::Stop(reason) => {
                self.stop_scrolling(reason);
                return Ok(());
            }
        }
        let height = self.height;
        let Some(auto) = self.auto.as_mut() else {
            return Ok(());
        };
        if desk.now().saturating_sub(auto.started) >= SCROLL_LIMIT {
            return Err(End::TimeLimit);
        }
        let delta = auto.delta();
        match desk.wheel(delta) {
            Ok(Sent::Yes) => {
                self.sent += i64::from(delta);
                self.set_paused(false);
            }
            Ok(Sent::Paused) => return self.wait(desk),
            Err(reason) => {
                self.stop_scrolling(reason);
                return Ok(());
            }
        }
        let Some(seen) = self.settle(desk)? else {
            return Ok(());
        };
        let Some(auto) = self.auto.as_mut() else {
            return Ok(());
        };
        match auto.after(seen, delta, desk.now(), height) {
            Next::Go => Ok(()),
            Next::End => Err(End::EndReached),
            Next::Lost => Err(End::LostMatch),
            Next::NoMovement => {
                self.stop_scrolling(ScrollStop::NoMovement);
                Ok(())
            }
        }
    }

    /// A held key: looks on without scrolling.
    fn wait(&mut self, desk: &mut dyn Desk) -> Result<(), End> {
        self.set_paused(true);
        self.look(desk, QUIET).map(drop)
    }

    fn set_paused(&mut self, paused: bool) {
        if self.paused != paused {
            self.paused = paused;
            (self.on_event)(Event::Paused(paused));
        }
    }

    /// `None` when a command is waiting: the step is then not judged.
    fn settle(&mut self, desk: &mut dyn Desk) -> Result<Option<Seen>, End> {
        let start = desk.now();
        let from = self.stitcher.position();
        let mut total = Looked::default();
        let mut quiet_since = start;
        loop {
            let looked = self.look(desk, QUIET)?;
            total.rows += looked.rows;
            let now = desk.now();
            if looked.changed {
                total.changed = true;
                quiet_since = now;
            }
            let waited = now.saturating_sub(start);
            let quiet = now.saturating_sub(quiet_since) >= QUIET;
            if (total.changed && quiet) || (!total.changed && waited >= UNCHANGED_WAIT) {
                break;
            }
            if waited >= SETTLE_LIMIT {
                break;
            }
            // Done, Cancel and Stop must not wait for a page that keeps moving.
            if let Some(command) = desk.command() {
                return match command {
                    Command::Done => Err(End::Done),
                    Command::Lock => Err(End::Locked),
                    Command::Cancel => Err(End::Cancelled),
                    Command::StopScrolling => {
                        self.stop_scrolling(ScrollStop::Requested);
                        Ok(None)
                    }
                    Command::Scroll => continue,
                };
            }
        }
        let extent = desk.extent();
        Ok(Some(Seen {
            // Going over rows already joined is movement too.
            advanced: total
                .rows
                .max(self.stitcher.position().saturating_sub(from)),
            lost: self.lost.is_some(),
            at_end: extent
                .is_some_and(|e| e.total > e.view && e.position + e.view >= e.total * (1.0 - 1e-4)),
        }))
    }

    /// Waits for one frame and joins it.
    fn look(&mut self, desk: &mut dyn Desk, wait: Duration) -> Result<Looked, End> {
        let Some(frame) = desk.frame(wait)? else {
            return Ok(Looked::default());
        };
        let reading = self.reading(desk);
        let before = self.progress();
        let mut looked = Looked {
            rows: 0,
            changed: true,
        };
        match self.stitcher.push(frame, reading) {
            Step::Appended { rows } => {
                looked.rows = rows;
                self.lost = None;
            }
            Step::Unchanged | Step::Finished => self.lost = None,
            Step::Refused(reason) => self.lost = Some(reason),
            Step::Full => {
                self.report();
                return Err(End::Full);
            }
        }
        if self.progress() != before {
            self.report();
        }
        Ok(looked)
    }

    fn reading(&self, desk: &mut dyn Desk) -> Reading {
        Reading {
            at: desk.now(),
            extent: desk.extent(),
            wheel: self.wheel_now(),
        }
    }

    /// `None` while the match is lost: the view is then not where the wheel says, and saying so
    /// would refuse the frame that finds it again.
    fn wheel_now(&self) -> Option<Wheel> {
        self.lost.is_none().then(|| Wheel {
            notches: self.sent as f64 / f64::from(auto::NOTCH),
        })
    }

    fn progress(&self) -> Event {
        Event::Progress {
            rows: self.stitcher.height(),
            max_rows: self.stitcher.max_height(),
            lost: self.lost,
            marks: u32::try_from(self.stitcher.marks().len()).unwrap_or(u32::MAX),
            warnings: self.stitcher.warnings().count(),
        }
    }

    fn report(&mut self) {
        let progress = self.progress();
        (self.on_event)(progress);
    }
}

#[cfg(test)]
mod tests;
