//! The real desktop behind [`Desk`].

use std::sync::PoisonError;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use tt_core::capture::scroll::{Command, Desk, End, Gate, ScrollStop, Sent};
use tt_core::capture::stitch::{DEFAULT_MARGIN, Extent};
use tt_core::capture::{Picture, Rect, scroll::Command::Scroll};

use super::frames::Frames;
use super::position::Positions;
use super::target::{self, Watched};
use super::{Halted, middle};
use crate::focus::Target;

pub(super) struct WinDesk {
    frames: Frames,
    positions: Option<Positions>,
    watched: Watched,
    commands: Receiver<Command>,
    halted: Halted,
    start: Instant,
}

impl WinDesk {
    /// The desk and the stitcher's margin for the monitor of the region.
    pub(super) fn new(
        region: Rect,
        target: Target,
        commands: Receiver<Command>,
        halted: Halted,
    ) -> (Self, u32) {
        let at = middle(region);
        let margin = DEFAULT_MARGIN * target::dpi_at(at) / 96;
        let desk = Self {
            frames: Frames::new(region),
            positions: Positions::start(target.id(), at),
            watched: Watched::new(target, region),
            commands,
            halted,
            start: Instant::now(),
        };
        (desk, margin)
    }
}

impl Desk for WinDesk {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn frame(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
        self.watched.check()?;
        self.frames.next(wait)
    }

    fn extent(&mut self) -> Option<Extent> {
        self.positions.as_mut()?.read()
    }

    fn command(&mut self) -> Option<Command> {
        let command = self.commands.try_recv().ok();
        // A new start puts the pointer in place again.
        if command == Some(Scroll) {
            self.watched.forget_pointer();
        }
        command
    }

    fn gate(&mut self) -> Gate {
        self.watched.gate()
    }

    fn wheel(&mut self, delta: i32) -> Result<Sent, ScrollStop> {
        let halted = self.halted.lock().unwrap_or_else(PoisonError::into_inner);
        if *halted {
            return Err(ScrollStop::Requested);
        }
        self.watched.wheel(delta)
    }
}
