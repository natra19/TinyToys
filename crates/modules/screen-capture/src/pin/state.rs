//! The numbers of pinned pictures: the budget, zoom, opacity and where things lie. Pure.

use std::cell::Cell;
use std::rc::Rc;

use tt_core::capture::Rect;

/// Most pictures pinned at once.
pub(crate) const MAX_PINS: u32 = 8;
/// Most pixels held by all of them together.
pub(crate) const MAX_PIXELS: u64 = 40_000_000;
/// Zoom steps in percent: one picture pixel is one screen pixel at 100.
const STEPS: [u32; 11] = [25, 33, 50, 67, 75, 100, 125, 150, 200, 300, 400];
pub(crate) const OPAQUE: u32 = 100;
const FAINTEST: u32 = 30;
const OPACITY_STEP: u32 = 10;
/// Longest side of the picture in a pin, in physical pixels: half of the 32,767 the software
/// renderer can address, past which it panics while painting.
pub(crate) const MAX_SIDE: u32 = 16_384;
/// Most pixels of the picture in a pin: two 4K screens. The window's buffer is as large as the
/// window, about 66 MB at this size.
pub(crate) const MAX_SHOWN_PIXELS: u64 = 16_600_000;

/// Why a picture was not pinned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The other pins leave no room.
    Full,
    /// This picture alone is over the limit.
    TooLarge,
}

impl Refused {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Full => "Close a pinned picture first.",
            Self::TooLarge => "This picture is too large to pin (over 40 megapixels).",
        }
    }
}

/// What the pins of one module hold together.
#[derive(Clone, Default)]
pub(crate) struct Budget(Rc<Cell<(u32, u64)>>);

impl Budget {
    /// Room for one more picture of `pixels`, given back when the slot is dropped.
    pub(crate) fn reserve(&self, pixels: u64) -> Result<Slot, Refused> {
        if pixels > MAX_PIXELS {
            return Err(Refused::TooLarge);
        }
        let (pins, used) = self.0.get();
        if pins >= MAX_PINS || used + pixels > MAX_PIXELS {
            return Err(Refused::Full);
        }
        self.0.set((pins + 1, used + pixels));
        Ok(Slot {
            budget: self.clone(),
            pixels,
        })
    }

    #[cfg(test)]
    pub(crate) fn used(&self) -> (u32, u64) {
        self.0.get()
    }
}

pub(crate) struct Slot {
    budget: Budget,
    pixels: u64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (pins, used) = self.budget.0.get();
        self.budget.0.set((pins - 1, used - self.pixels));
    }
}

/// Whether a picture at this zoom is within what a window can show.
fn allowed(picture: (u32, u32), percent: u32) -> bool {
    let (width, height) = scaled(picture, percent);
    let pixels = u64::from(width) * u64::from(height);
    width <= MAX_SIDE && height <= MAX_SIDE && pixels <= MAX_SHOWN_PIXELS
}

/// The next zoom step up (`direction` > 0) or down. A step past the limits is not taken.
pub(crate) fn zoomed(picture: (u32, u32), percent: u32, direction: i32) -> u32 {
    let next = if direction > 0 {
        STEPS
            .iter()
            .find(|&&step| step > percent)
            .filter(|&&step| allowed(picture, step))
    } else {
        STEPS.iter().rev().find(|&&step| step < percent)
    };
    next.copied().unwrap_or(percent)
}

pub(crate) fn faded(opacity: u32, direction: i32) -> u32 {
    let next = if direction > 0 {
        opacity + OPACITY_STEP
    } else {
        opacity.saturating_sub(OPACITY_STEP)
    };
    next.clamp(FAINTEST, OPAQUE)
}

/// The largest step up to 100 % at which the picture fits `room`; else the smallest step, or
/// less for a picture so long that even that is past the limits.
pub(crate) fn first_zoom(picture: (u32, u32), room: (u32, u32)) -> u32 {
    let fits = |percent: u32| {
        let (width, height) = scaled(picture, percent);
        width <= room.0 && height <= room.1 && allowed(picture, percent)
    };
    let steps = STEPS.iter().rev().copied();
    let fitting = steps.filter(|&step| step <= 100).find(|&step| fits(step));
    fitting.unwrap_or_else(|| {
        let most = (1..=STEPS[0]).rev().find(|&step| allowed(picture, step));
        most.unwrap_or(1)
    })
}

/// The picture's size on screen at this zoom, in physical pixels.
pub(crate) fn scaled(picture: (u32, u32), percent: u32) -> (u32, u32) {
    let at = |side: u32| ((u64::from(side) * u64::from(percent) + 50) / 100).max(1) as u32;
    (at(picture.0), at(picture.1))
}

/// The window around the picture, and where the picture lies in it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub window: (u32, u32),
    pub x: u32,
    pub y: u32,
    pub picture: (u32, u32),
}

/// `border` surrounds the picture; `least` is what the bar over it needs.
pub(crate) fn layout(picture: (u32, u32), percent: u32, border: u32, least: (u32, u32)) -> Layout {
    let shown = scaled(picture, percent);
    let shown = (shown.0.min(MAX_SIDE), shown.1.min(MAX_SIDE));
    let window = (
        (shown.0 + 2 * border).max(least.0),
        (shown.1 + 2 * border).max(least.1),
    );
    Layout {
        window,
        x: (window.0 - shown.0) / 2,
        y: (window.1 - shown.1) / 2,
        picture: shown,
    }
}

/// The window's corner after a zoom, so that the picture point under `anchor` (window
/// coordinates) stays where it is on screen.
pub(crate) fn anchored(
    at: (i64, i64),
    old: &Layout,
    new: &Layout,
    anchor: (i64, i64),
) -> (i64, i64) {
    let along = |at: i64, anchor: i64, old: (u32, u32), new: (u32, u32)| {
        let part = (anchor - i64::from(old.0)) as f64 / f64::from(old.1.max(1));
        let there = (part.clamp(0.0, 1.0) * f64::from(new.1)).round() as i64;
        at + anchor - (i64::from(new.0) + there)
    };
    (
        along(
            at.0,
            anchor.0,
            (old.x, old.picture.0),
            (new.x, new.picture.0),
        ),
        along(
            at.1,
            anchor.1,
            (old.y, old.picture.1),
            (new.y, new.picture.1),
        ),
    )
}

/// Moves `at` so that at least `keep` pixels of a window of `size` stay inside `work`.
pub(crate) fn kept(at: (i64, i64), size: (u32, u32), work: Rect, keep: i64) -> (i64, i64) {
    if work.is_empty() {
        return at;
    }
    let along = |at: i64, size: u32, from: i64, to: i64| {
        let keep = keep.min(i64::from(size));
        let low = from + keep - i64::from(size);
        at.clamp(low, (to - keep).max(low))
    };
    (
        along(at.0, size.0, work.left(), work.right()),
        along(at.1, size.1, work.top(), work.bottom()),
    )
}

#[cfg(test)]
mod tests;
