//! The second reading of the position: scroll bar, UI Automation, wheel.

use std::time::Duration;

use super::Scrolling;

/// Smallest difference from a source that counts as disagreement, in pixels.
const MIN_SLACK: f64 = 8.0;
/// The same as a share of the step.
const SLACK_SHARE: f64 = 0.1;
/// A content length that changes by more than this share drops the source.
const LENGTH_JUMP: f64 = 0.05;

/// Where a scrolled element is, in its own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    /// First visible unit, from 0.
    pub position: f64,
    /// Visible units.
    pub view: f64,
    /// All units of the content.
    pub total: f64,
    /// Height of the scrolled element in pixels.
    pub viewport_px: u32,
}

impl Extent {
    /// From UI Automation's vertical scroll percent and view size (both 0 to 100). `None` when
    /// the element cannot scroll.
    pub fn from_percent(percent: f64, view_size: f64, viewport_px: u32) -> Option<Self> {
        let valid = (0.0..=100.0).contains(&percent) && view_size > 0.0 && view_size < 100.0;
        valid.then(|| Self {
            position: percent / 100.0 * (100.0 - view_size),
            view: view_size,
            total: 100.0,
            viewport_px,
        })
    }

    pub(super) fn at_end(&self) -> bool {
        self.total > self.view && self.position + self.view >= self.total - self.total * 1e-4
    }

    fn pixels_per_unit(&self) -> Option<f64> {
        let scale = f64::from(self.viewport_px) / self.view;
        (scale.is_finite() && scale > 0.0).then_some(scale)
    }

    fn length(&self) -> f64 {
        self.total / self.view
    }
}

/// Wheel movement, as notches added up since the capture started; down is positive. Sent by
/// TinyToys in automatic mode, seen through raw input in manual mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub notches: f64,
}

/// What is known about one frame besides its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// Time of the frame since any fixed moment of this capture.
    pub at: Duration,
    pub extent: Option<Extent>,
    pub wheel: Option<Wheel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// A source measured the same distance.
    Confirms,
    /// No source can tell.
    Silent,
    Contradicts,
}

#[derive(Debug)]
pub(super) struct Sources {
    scrolling: Scrolling,
    /// Readings of the anchor frame.
    anchor: Reading,
    extent_dropped: bool,
    /// Pixels per notch of the last step, and whether two steps agreed on it.
    per_notch: Option<(f64, bool)>,
}

fn slack(distance: f64) -> f64 {
    MIN_SLACK.max(distance.abs() * SLACK_SHARE)
}

impl Sources {
    pub(super) fn new(first: Reading, scrolling: Scrolling) -> Self {
        Self {
            scrolling,
            anchor: first,
            extent_dropped: false,
            per_notch: None,
        }
    }

    pub(super) fn set_scrolling(&mut self, scrolling: Scrolling, wheel: Option<Wheel>) {
        self.scrolling = scrolling;
        self.anchor.wheel = wheel;
    }

    /// Pixels from the anchor to `now` by the scroll position, with the accepted slack.
    fn by_extent(&mut self, now: &Reading) -> Option<(f64, f64)> {
        let (old, new) = (self.anchor.extent?, now.extent?);
        if (new.length() / old.length() - 1.0).abs() > LENGTH_JUMP {
            self.extent_dropped = true;
        }
        if self.extent_dropped {
            return None;
        }
        let distance = (new.position - old.position) * new.pixels_per_unit()?;
        distance.is_finite().then(|| (distance, slack(distance)))
    }

    fn turned(&self, now: &Reading) -> Option<f64> {
        let turned = now.wheel?.notches - self.anchor.wheel?.notches;
        (turned != 0.0).then_some(turned)
    }

    /// The same by the wheel, once two steps agreed on the distance of a notch.
    fn by_wheel(&self, now: &Reading) -> Option<(f64, f64)> {
        let (per_notch, true) = self.per_notch? else {
            return None;
        };
        let distance = self.turned(now)? * per_notch;
        Some((distance, slack(distance)))
    }

    /// The expected distance, for matching frames that are not exactly equal.
    pub(super) fn distance(&mut self, now: &Reading) -> Option<(f64, f64)> {
        self.by_extent(now).or_else(|| self.by_wheel(now))
    }

    pub(super) fn check(&mut self, now: &Reading, dy: isize) -> Verdict {
        let dy = dy as f64;
        let mut verdict = Verdict::Silent;
        if let Some((distance, slack)) = self.by_extent(now) {
            if (dy - distance).abs() > slack {
                return Verdict::Contradicts;
            }
            verdict = Verdict::Confirms;
        }
        // An unmoved view does not contradict the wheel: the content may be at its end.
        let Some(turned) = self.turned(now).filter(|_| dy != 0.0) else {
            return verdict;
        };
        if turned.signum() != dy.signum() {
            return Verdict::Contradicts;
        }
        // A smooth scroll is caught on its way, so the wheel only bounds the distance.
        match self.by_wheel(now) {
            Some((distance, slack)) if dy.abs() > distance.abs() + slack => Verdict::Contradicts,
            Some((distance, slack)) if (dy - distance).abs() <= slack => Verdict::Confirms,
            _ => verdict,
        }
    }

    pub(super) fn accept(&mut self, now: Reading, dy: isize) {
        if self.scrolling == Scrolling::Automatic
            && let Some(turned) = self.turned(&now)
            && dy != 0
        {
            let per_notch = dy as f64 / turned;
            let agreed = self.per_notch.is_some_and(|(last, agreed)| {
                agreed || (per_notch - last).abs() <= last.abs() * SLACK_SHARE
            });
            let kept = match self.per_notch {
                Some((last, true)) => last,
                _ => per_notch,
            };
            self.per_notch = Some((kept, agreed));
        }
        self.anchor = now;
    }

    /// The view did not move: later wheel movement counts from here.
    pub(super) fn unmoved(&mut self, now: &Reading) {
        if self.scrolling == Scrolling::Manual || self.anchor.wheel.is_none() {
            self.anchor.wheel = now.wheel;
        }
        if self.anchor.extent.is_none() {
            self.anchor.extent = now.extent;
        }
    }
}
