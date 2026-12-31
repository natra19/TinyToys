//! What the resize panel holds: the two fields, the lock and what they come to. No window here.

use tt_core::capture::document::{ResizeError, check_size};
use tt_win::image_clip::MAX_DIB_PIXELS;

const TOO_SMALL: &str = "Enter at least 1 px.";
const TOO_LARGE: &str = "Too large: at most 30,000 px a side and 400 MB (100 million pixels).";
const PNG_ONLY: &str = "Over 40 megapixels: copied as PNG only, and it can\u{2019}t be pinned.";

/// A side of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Width,
    Height,
}

#[derive(Clone, Debug)]
pub(crate) struct Sizing {
    /// The crop: what 100 % is, and the proportions the lock keeps.
    full: (u32, u32),
    pub width: String,
    pub height: String,
    pub lock: bool,
    /// The side typed last, which the lock follows.
    led: Side,
}

/// `length` in the proportion `to : from`, at least 1.
fn proportion(length: u32, to: u32, from: u32) -> u32 {
    let from = u64::from(from.max(1));
    let scaled = (u64::from(length) * u64::from(to) + from / 2) / from;
    u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
}

fn number(text: &str) -> Option<u32> {
    let text = text.trim();
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
        // a longer number than fits is too large all the same
        .then(|| text.parse().unwrap_or(u32::MAX))
}

impl Sizing {
    /// `full` is the crop, `now` what it comes out at.
    pub(crate) fn new(full: (u32, u32), now: (u32, u32)) -> Self {
        Self {
            full,
            width: now.0.to_string(),
            height: now.1.to_string(),
            lock: true,
            led: Side::Width,
        }
    }

    pub(crate) fn typed(&mut self, side: Side, text: String) {
        match side {
            Side::Width => self.width = text,
            Side::Height => self.height = text,
        }
        self.led = side;
        self.follow();
    }

    /// A share of the crop's own size.
    pub(crate) fn percent(&mut self, percent: u32) {
        self.width = proportion(self.full.0, percent, 100).to_string();
        self.height = proportion(self.full.1, percent, 100).to_string();
    }

    pub(crate) fn set_lock(&mut self, lock: bool) {
        self.lock = lock;
        self.follow();
    }

    /// With the lock, the other side keeps the proportions of the one typed last.
    fn follow(&mut self) {
        if !self.lock {
            return;
        }
        let (led, full) = match self.led {
            Side::Width => (&self.width, self.full),
            Side::Height => (&self.height, (self.full.1, self.full.0)),
        };
        let other = number(led)
            .filter(|&n| n > 0)
            .map_or_else(String::new, |n| proportion(n, full.1, full.0).to_string());
        match self.led {
            Side::Width => self.height = other,
            Side::Height => self.width = other,
        }
    }

    /// The size the fields ask for, or why it cannot be had.
    pub(crate) fn target(&self) -> Result<(u32, u32), &'static str> {
        let (width, height) = number(&self.width)
            .zip(number(&self.height))
            .ok_or(TOO_SMALL)?;
        match check_size(width, height) {
            Ok(()) => Ok((width, height)),
            Err(ResizeError::TooSmall) => Err(TOO_SMALL),
            Err(ResizeError::TooLarge) => Err(TOO_LARGE),
        }
    }

    /// What to know about a size that can be had.
    pub(crate) fn note(&self) -> &'static str {
        match self.target() {
            Ok((w, h)) if u64::from(w) * u64::from(h) > MAX_DIB_PIXELS => PNG_ONLY,
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests;
