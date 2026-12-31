//! What the stitcher says back: per frame, and about the finished picture.

use super::super::picture::Picture;

/// What became of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The picture grew by this many rows.
    Appended { rows: u32 },
    /// Nothing new: the view did not move, or moved over rows already joined.
    Unchanged,
    /// The end of the content: nothing has changed for a while.
    Finished,
    /// Nothing was joined. The user should scroll back a little.
    Refused(Refusal),
    /// The picture reached [`super::Stitcher::max_height`]; no more frames are taken.
    Full,
}

/// Why a frame was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No offset explains the frame.
    NoMatch,
    /// Two or more offsets explain it about equally well.
    Ambiguous,
    /// The step is over a quarter of the scrolling height.
    TooFar,
    /// The content repeats and something in it changed.
    Repeating,
    /// The pixels and a position source disagree.
    Disagrees,
    /// The view went above the first frame.
    AboveStart,
    /// The view went back although TinyToys only scrolls forward.
    Backwards,
    /// The frame has another size than the first one.
    SizeChanged,
}

/// Why a place in the picture should be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// First join after frames were refused.
    AfterLoss,
    /// The frames were only nearly equal.
    Tolerant,
    /// The content repeats and no position source confirmed the step.
    Repeating,
    /// Something that does not scroll may have been copied into the page.
    Floating,
}

/// Rows `top..bottom` of the picture that should be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub top: u32,
    pub bottom: u32,
    pub doubt: Doubt,
}

/// Warnings about the whole picture. Once raised they stay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Warnings {
    /// Matching was lost along the way.
    pub lost: bool,
    /// The page repeats itself.
    pub repeats: bool,
    /// Some images may not have loaded.
    pub images_missing: bool,
    /// At least one join was confirmed by nothing but the picture.
    pub unconfirmed: bool,
}

impl Warnings {
    /// How many are raised.
    pub fn count(&self) -> u32 {
        [
            self.lost,
            self.repeats,
            self.images_missing,
            self.unconfirmed,
        ]
        .into_iter()
        .map(u32::from)
        .sum()
    }
}

/// The whole picture could not be allocated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not enough memory for the picture")]
pub struct OutOfMemory;

/// The joined picture and what to tell the user about it.
#[derive(Debug)]
pub struct Stitched {
    pub picture: Picture,
    pub warnings: Warnings,
    /// Sorted by row.
    pub marks: Vec<Mark>,
}
