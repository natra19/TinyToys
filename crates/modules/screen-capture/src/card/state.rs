//! What the card shows and when it goes away. Pure: the clock is given.

use std::time::Duration;

use tt_core::capture::{Point, Rect};
use tt_win::image_clip::Copied;

use crate::output::Failure;

/// How long the card stays without the pointer or the keyboard on it.
pub(crate) const STAYS: Duration = Duration::from_secs(6);
/// Logical width of the capture and recording cards.
pub(crate) const CARD_WIDTH: f32 = 272.0;
/// Logical height of the thumbnail picture in a card, and its minimum on a short screen.
pub(crate) const PICTURE_HEIGHT: f32 = 144.0;
#[cfg(test)]
pub(crate) const MIN_PICTURE_HEIGHT: f32 = 48.0;
/// Logical distance from a corner window to the edges of the work area.
pub(crate) const MARGIN: u32 = 16;

/// Physical size of a logical `(width, height)` on a monitor at `dpi`.
pub(crate) fn physical_size(logical: (f32, f32), dpi: u32) -> (u32, u32) {
    let scale = dpi.max(1) as f32 / 96.0;
    (
        (logical.0 * scale).ceil().max(1.0) as u32,
        (logical.1 * scale).ceil().max(1.0) as u32,
    )
}

/// Picture height (logical px) that lets a card fit inside `work` with `MARGIN` and `above`
/// physical pixels taken below it. Shrinks the picture first so the buttons stay whole.
pub(crate) fn picture_height(
    work: Rect,
    dpi: u32,
    wanted_height_logical: f32,
    current_picture_logical: f32,
    above_physical: u32,
) -> f32 {
    if work.is_empty() || dpi == 0 {
        return PICTURE_HEIGHT;
    }
    let scale = dpi as f32 / 96.0;
    let available =
        work.height as f32 / scale - 2.0 * MARGIN as f32 - above_physical as f32 / scale;
    let chrome = (wanted_height_logical - current_picture_logical).max(0.0);
    let room = available - chrome;
    if room >= PICTURE_HEIGHT {
        PICTURE_HEIGHT
    } else if room > 0.0 {
        room.floor()
    } else {
        0.0
    }
}

/// Bottom-right top-left corner for a window of physical `size` inside `work`, inset by
/// `MARGIN` scaled to `dpi` and shifted up by `above` physical pixels. Always clamped inside
/// `work` so it never runs off any edge, whatever the scale, negative coordinates, or taskbar
/// side.
pub(crate) fn corner_place(work: Rect, dpi: u32, size: (u32, u32), above: u32) -> Point {
    let percent = (dpi.max(1) * 100 + 48) / 96;
    let margin = i64::from(tt_core::capture::geometry::scale_px(MARGIN, percent));
    let w = i64::from(size.0);
    let h = i64::from(size.1);
    let min_x = work.left() + margin;
    let max_x = work.right() - margin - w;
    let x = if max_x >= min_x {
        max_x
    } else {
        (work.right() - w).max(work.left())
    };
    let min_y = work.top() + margin;
    let max_y = work.bottom() - margin - h;
    let wanted_y = max_y - i64::from(above);
    let y = if max_y >= min_y {
        wanted_y.clamp(min_y, max_y)
    } else {
        (work.bottom() - h).max(work.top())
    };
    Point {
        x: x as i32,
        y: y as i32,
    }
}

pub(crate) const PNG_ONLY: &str = "Copied as PNG only. Some apps can’t paste a picture this large.";
pub(crate) const BUSY: &str = "Clipboard is busy. Try again.";
pub(crate) const NO_MEMORY: &str = "Not enough memory for this picture.";
pub(crate) const STILL_COPIED: &str = "The picture is still on the clipboard.";

/// The hide timer.
#[derive(Debug, Default)]
pub(crate) struct Hide {
    deadline: Duration,
    hovered: bool,
}

/// What the timer's owner does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Hide,
    /// Ask again after this long.
    Wait(Duration),
}

impl Hide {
    pub(crate) fn shown(now: Duration) -> Self {
        Self {
            deadline: now + STAYS,
            hovered: false,
        }
    }

    /// The pointer came or went; the time starts over when it goes.
    pub(crate) fn hover(&mut self, hovered: bool, now: Duration) {
        if self.hovered && !hovered {
            self.deadline = now + STAYS;
        }
        self.hovered = hovered;
    }

    /// `focused`: the card has the keyboard.
    pub(crate) fn poll(&mut self, focused: bool, now: Duration) -> Next {
        if self.hovered || focused {
            self.deadline = now + STAYS;
        }
        if now >= self.deadline {
            Next::Hide
        } else {
            Next::Wait(self.deadline - now)
        }
    }
}

/// What has happened to the capture so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    /// The clipboard holds it.
    pub copied: Option<Copied>,
    /// A file holds it.
    pub saved: bool,
    /// What the last action failed with.
    pub copy_failed: Option<Failure>,
    pub save_failed: Option<Failure>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Content {
    pub headline: &'static str,
    pub ok: bool,
    pub error: String,
    pub note: String,
    pub show_copy: bool,
    /// Offer "Choose folder" instead of "Save".
    pub save_failed: bool,
}

/// The message of a failed save, without what the clipboard holds.
pub(crate) fn save_message(failure: Failure) -> &'static str {
    match failure {
        Failure::DiskFull => "Not saved: the disk is full.",
        Failure::Memory => NO_MEMORY,
        Failure::Text => "Not saved: the text could not be drawn.",
        Failure::Folder | Failure::Clipboard | Failure::ClipboardBusy => {
            "Not saved: can’t write to that folder."
        }
    }
}

pub(crate) fn copy_message(failure: Failure) -> &'static str {
    match failure {
        Failure::ClipboardBusy => BUSY,
        Failure::Memory => NO_MEMORY,
        Failure::Text => "Not copied: the text could not be drawn.",
        Failure::Clipboard | Failure::DiskFull | Failure::Folder => "Couldn’t copy the picture.",
    }
}

pub(crate) fn content(outcome: Outcome) -> Content {
    let Outcome {
        copied,
        saved,
        copy_failed,
        save_failed,
    } = outcome;
    let headline = match (copied, saved, copy_failed, save_failed) {
        (_, _, Some(_), _) => "Not copied",
        (_, _, None, Some(_)) => "Not saved",
        (Some(_), _, None, None) => "Copied",
        (None, true, None, None) => "Saved",
        (None, false, None, None) => "Captured",
    };
    let mut error = String::new();
    if let Some(failure) = save_failed {
        error.push_str(save_message(failure));
        if copied.is_some() {
            error.push(' ');
            error.push_str(STILL_COPIED);
        }
    }
    if let Some(failure) = copy_failed {
        if !error.is_empty() {
            error.push(' ');
        }
        error.push_str(copy_message(failure));
    }
    let note = if copied == Some(Copied::PngOnly) {
        PNG_ONLY.to_owned()
    } else {
        String::new()
    };
    Content {
        headline,
        ok: copy_failed.is_none() && save_failed.is_none(),
        error,
        note,
        show_copy: copied.is_none(),
        save_failed: save_failed.is_some_and(|f| matches!(f, Failure::DiskFull | Failure::Folder)),
    }
}

#[cfg(test)]
mod tests;
