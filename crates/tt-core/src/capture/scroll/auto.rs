//! How far each automatic wheel step goes, and when scrolling is over.

use std::time::Duration;

/// Wheel units of one notch.
pub(super) const NOTCH: i32 = 120;
/// The first step: half a notch.
const START: i32 = NOTCH / 2;
const SMALLEST: i32 = NOTCH / 4;
const LARGEST: i32 = 3 * NOTCH;
/// A step aims at this share of the frame height. The stitcher refuses more than a quarter of
/// the scrolling height, which is the frame less header and footer.
const AIM: u32 = 6;
/// Steps without movement that mean the end, or that the target does not scroll.
const STILL_LIMIT: u32 = 3;
/// Steps back in a row after a lost match, before one forward again.
const BACK_LIMIT: u32 = 3;
/// Scrolling ends after this long without a match.
pub(super) const LOST_LIMIT: Duration = Duration::from_secs(10);

/// What one step showed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    /// Pixels the view went on.
    pub advanced: u32,
    pub lost: bool,
    pub at_end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    Go,
    End,
    NoMovement,
    Lost,
}

#[derive(Debug)]
pub(super) struct Auto {
    pub started: Duration,
    size: i32,
    back: u32,
    lost_since: Option<Duration>,
    still: u32,
    moved: bool,
    /// A step under a notch showed nothing.
    ignored_small: bool,
    /// A whole notch once the target proved to round smaller movements away.
    smallest: i32,
}

impl Auto {
    pub(super) fn new(now: Duration) -> Self {
        Self {
            started: now,
            size: START,
            back: 0,
            lost_since: None,
            still: 0,
            moved: false,
            ignored_small: false,
            smallest: SMALLEST,
        }
    }

    /// The next wheel movement. Negative takes a step back to find the lost match.
    pub(super) fn delta(&self) -> i32 {
        if !self.back.is_multiple_of(BACK_LIMIT + 1) {
            -self.size
        } else {
            self.size
        }
    }

    pub(super) fn after(&mut self, seen: Seen, delta: i32, now: Duration, height: u32) -> Next {
        if seen.advanced > 0 {
            self.lost_since = None;
        }
        // Kept until rows are joined again, so that losing and finding the same place for
        // ever also ends.
        if seen.lost {
            self.lost_since.get_or_insert(now);
        }
        if let Some(since) = self.lost_since
            && now.saturating_sub(since) >= LOST_LIMIT
        {
            return Next::Lost;
        }
        if seen.lost {
            // A step that is too long must be free to shrink.
            (self.ignored_small, self.smallest) = (false, SMALLEST);
            self.back += 1;
            return Next::Go;
        }
        // A lost match means the step was too long: go on with half of it.
        if self.back > 0 {
            self.size = (self.size / 2).max(SMALLEST);
            self.back = 0;
            return Next::Go;
        }
        if delta < 0 {
            return Next::Go;
        }
        if seen.advanced > 0 {
            self.moved = true;
            self.still = 0;
            if self.ignored_small && delta >= NOTCH {
                self.smallest = NOTCH;
            }
            let aim = f64::from(height / AIM);
            let wanted = (aim * f64::from(delta) / f64::from(seen.advanced)) as i32;
            let largest = (delta * 3 / 2).clamp(self.smallest, LARGEST);
            self.size = wanted.clamp(self.smallest, largest);
            return Next::Go;
        }
        self.still += 1;
        if self.moved && seen.at_end {
            return Next::End;
        }
        if self.still >= STILL_LIMIT {
            return if self.moved {
                Next::End
            } else {
                Next::NoMovement
            };
        }
        // Some targets ignore less than a notch.
        self.ignored_small |= delta < NOTCH;
        self.size = self.size.max(NOTCH);
        Next::Go
    }
}
