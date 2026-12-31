//! One finished capture, as the flow before it hands it to what comes after.

use std::path::PathBuf;
use std::sync::Arc;

use tt_core::capture::document::Document;
use tt_core::capture::names::Stamp;
use tt_core::capture::stitch::{Mark, Stitched, Warnings};
use tt_core::capture::{Picture, Rect};

/// The monitor the capture was taken on: where the card appears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Work area in physical desktop pixels.
    pub work: Rect,
    pub dpi: u32,
}

/// The picture, the drawings on it and what is known about it. Cloning is cheap: the pixels are
/// shared.
#[derive(Clone, Debug)]
pub(crate) struct Shot {
    /// The pixels without drawings.
    pub base: Arc<Picture>,
    /// Crop and drawings.
    pub document: Document,
    /// Local time of the capture, for the file name.
    pub taken: Stamp,
    pub warnings: Warnings,
    /// Joins to check, in rows of `base`.
    pub marks: Vec<Mark>,
    /// A scrolling capture.
    pub long: bool,
    /// The file it was saved as; a later save replaces it.
    pub saved: Option<PathBuf>,
    pub place: Place,
    /// Where the picture was on screen, for what opens beside it or over it.
    pub at: Option<Rect>,
}

impl Shot {
    /// A still capture without drawings. `None` for an empty picture.
    pub(crate) fn new(base: Picture, taken: Stamp, place: Place) -> Option<Self> {
        let scale = (place.dpi * 100 + 48) / 96;
        let document = Document::new(base.width(), base.height(), scale)?;
        Some(Self {
            base: Arc::new(base),
            document,
            taken,
            warnings: Warnings::default(),
            marks: Vec::new(),
            long: false,
            saved: None,
            place,
            at: None,
        })
    }

    /// A scrolling capture.
    pub(crate) fn stitched(stitched: Stitched, taken: Stamp, place: Place) -> Option<Self> {
        let Stitched {
            picture,
            warnings,
            marks,
        } = stitched;
        Some(Self {
            warnings,
            marks,
            long: true,
            ..Self::new(picture, taken, place)?
        })
    }
}
