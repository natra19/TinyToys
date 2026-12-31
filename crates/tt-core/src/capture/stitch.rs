//! Stitching of scrolling frames into one picture: fixed bands, offsets, a second position
//! source, refusals, warnings and marks for joins that should be looked at.
//!
//! Frames go in, a [`Step`] comes out for each, and [`Stitcher::finish`] returns the picture.
//! A frame that cannot be joined with certainty is refused and changes nothing.

#[cfg(test)]
pub(super) use canvas::FAIL as FAIL_PICTURE;
mod canvas;
mod detect;
mod join;
mod matcher;
mod report;
mod signature;
mod source;
mod tolerant;

use std::time::Duration;

pub use report::{Doubt, Mark, OutOfMemory, Refusal, Step, Stitched, Warnings};
pub use source::{Extent, Reading, Wheel};

use super::picture::{BYTES_PER_PIXEL, Picture};
use canvas::Canvas;
use matcher::{Found, Matched, Matcher};
use source::{Sources, Verdict};

/// Lowest frame that can be stitched.
pub const MIN_HEIGHT: u32 = 200;
/// Longest joined picture, footer included. Wide frames stop earlier, because of [`MAX_BYTES`].
pub const MAX_ROWS: u32 = 30_000;
/// Memory for the joined picture and the two frames held while one is joined to it.
pub const MAX_BYTES: u64 = 390_000_000;
/// Columns at both edges left out of matching unless the caller says otherwise.
pub const DEFAULT_MARGIN: u32 = 32;
/// Unchanged frames, over at least [`END_AFTER`], that end a capture.
const END_FRAMES: u32 = 3;
const END_AFTER: Duration = Duration::from_secs(1);

/// Who scrolls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scrolling {
    /// The user scrolls, in both directions. The wheel only tells the direction.
    #[default]
    Manual,
    /// TinyToys sends the wheel: forward only, and the wheel also bounds the distance.
    Automatic,
}

/// How a capture is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub scrolling: Scrolling,
    /// Columns at both edges left out of matching, for scroll bars: [`DEFAULT_MARGIN`] scaled
    /// with the DPI of the monitor. At most an eighth of the width is used.
    pub margin: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scrolling: Scrolling::default(),
            margin: DEFAULT_MARGIN,
        }
    }
}

/// Why a capture cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StitchError {
    #[error("frames must be at least {MIN_HEIGHT} px high")]
    TooShort,
}

/// Joins the frames of one capture.
#[derive(Debug)]
pub struct Stitcher {
    scrolling: Scrolling,
    /// The last accepted frame, and the row of the picture at its top.
    anchor: Picture,
    pos: usize,
    canvas: Canvas,
    matcher: Matcher,
    sources: Sources,
    notes: join::Notes,
    unchanged: u32,
    unchanged_since: Duration,
    full: bool,
}

impl Stitcher {
    /// Starts with the first frame and what the position sources say about it.
    pub fn new(first: Picture, reading: Reading, options: Options) -> Result<Self, StitchError> {
        if first.height() < MIN_HEIGHT || first.width() == 0 {
            return Err(StitchError::TooShort);
        }
        let scrolling = options.scrolling;
        Ok(Self {
            scrolling,
            canvas: Canvas::new(&first),
            anchor: first,
            pos: 0,
            matcher: Matcher::new(options.margin as usize),
            sources: Sources::new(reading, scrolling),
            notes: join::Notes::default(),
            unchanged: 0,
            unchanged_since: Duration::ZERO,
            full: false,
        })
    }

    /// The height at which the capture is full.
    pub fn max_height(&self) -> u32 {
        let row = u64::from(self.anchor.width()) * BYTES_PER_PIXEL as u64;
        let frame = self.anchor.height();
        let room = MAX_BYTES.saturating_sub(2 * row * u64::from(frame));
        u32::try_from(room / row)
            .map_or(MAX_ROWS, |rows| rows.min(MAX_ROWS))
            .max(frame)
    }

    /// Says who scrolls from now on. `wheel` is where the wheel stands: movement sent before
    /// this does not describe what comes after.
    pub fn set_scrolling(&mut self, scrolling: Scrolling, wheel: Option<Wheel>) {
        self.scrolling = scrolling;
        self.sources.set_scrolling(scrolling, wheel);
    }

    /// The row of the picture at the top of the last accepted frame.
    pub fn position(&self) -> u32 {
        u32::try_from(self.pos).unwrap_or(MAX_ROWS)
    }

    /// The warnings raised so far. Missing images are only known at the end.
    pub fn warnings(&self) -> Warnings {
        self.notes.warnings()
    }

    /// The marks noted so far, in the order they arose. [`Stitcher::finish`] can add more
    /// (floating elements) and trims them to the picture.
    pub fn marks(&self) -> &[Mark] {
        self.notes.marks()
    }

    /// Rows of the picture as it would be saved now.
    pub fn height(&self) -> u32 {
        let rows = self.canvas.rows() + self.notes.footer_rows(&self.anchor);
        u32::try_from(rows).unwrap_or(MAX_ROWS)
    }

    /// Takes the newest frame.
    pub fn push(&mut self, frame: Picture, reading: Reading) -> Step {
        if self.full {
            return Step::Full;
        }
        if frame.width() != self.anchor.width() || frame.height() != self.anchor.height() {
            return self.refuse(Refusal::SizeChanged);
        }
        match self.matcher.compare(&self.anchor, &frame) {
            Matched::Same => self.unmoved(&reading),
            Matched::Moved(found) => self.accept(frame, reading, found),
            Matched::Refused(Refusal::NoMatch) => match self.tolerant(&frame, &reading) {
                Some(found) if found.dy == 0 => self.unmoved(&reading),
                Some(found) => self.accept(frame, reading, found),
                None => self.refuse(Refusal::NoMatch),
            },
            Matched::Refused(reason) => self.refuse(reason),
        }
    }

    fn tolerant(&mut self, frame: &Picture, reading: &Reading) -> Option<Found> {
        let (expected, slack) = self.sources.distance(reading)?;
        tolerant::find(&self.anchor, frame, self.matcher.margin(), expected, slack)
    }

    fn unmoved(&mut self, reading: &Reading) -> Step {
        if self.sources.check(reading, 0) == Verdict::Contradicts {
            return self.refuse(Refusal::Disagrees);
        }
        self.sources.unmoved(reading);
        if self.unchanged == 0 {
            self.unchanged_since = reading.at;
        }
        self.unchanged = self.unchanged.saturating_add(1);
        let long_enough = self.unchanged >= END_FRAMES
            && reading.at.saturating_sub(self.unchanged_since) >= END_AFTER;
        if long_enough || reading.extent.is_some_and(|e| e.at_end()) {
            Step::Finished
        } else {
            Step::Unchanged
        }
    }

    fn refuse(&mut self, reason: Refusal) -> Step {
        self.unchanged = 0;
        self.notes.lost();
        Step::Refused(reason)
    }

    fn accept(&mut self, frame: Picture, reading: Reading, found: Found) -> Step {
        let verdict = self.sources.check(&reading, found.dy);
        if verdict == Verdict::Contradicts {
            return self.refuse(Refusal::Disagrees);
        }
        if found.dy < 0 && self.scrolling == Scrolling::Automatic {
            return self.refuse(Refusal::Backwards);
        }
        let Some(pos) = self.pos.checked_add_signed(found.dy) else {
            return self.refuse(Refusal::AboveStart);
        };
        self.unchanged = 0;
        self.sources.accept(reading, found.dy);
        let before = self.height();
        self.full = self.join(&frame, pos, &found, verdict);
        self.pos = pos;
        self.anchor = frame;
        if found.tolerant {
            self.matcher.forget();
        } else {
            self.matcher.accepted();
        }
        match self.height().saturating_sub(before) {
            _ if self.full => Step::Full,
            0 => Step::Unchanged,
            rows => Step::Appended { rows },
        }
    }
}

#[cfg(test)]
mod tests;
