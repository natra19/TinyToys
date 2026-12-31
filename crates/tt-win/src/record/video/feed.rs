//! Where the pictures of a recording come from: the screen, or generated ones in tests.

use std::time::Duration;

use tt_core::capture::Rect;

use crate::grab::{Frame, FrameSource, GrabError};

pub(crate) trait Shot {
    /// When it was composed, on [`super::clock`].
    fn time(&self) -> Duration;
    fn size(&self) -> (u32, u32);
    /// The pixels of `area` of the frame, rows without padding.
    fn read(&self, area: Rect) -> Result<Vec<u8>, GrabError>;
}

pub(crate) trait Feed {
    type Shot: Shot;
    /// The newest picture, waiting at most `timeout`; `None` when nothing changed.
    fn next(&mut self, timeout: Duration) -> Result<Option<Self::Shot>, GrabError>;
}

impl Shot for Frame {
    fn time(&self) -> Duration {
        Frame::time(self)
    }

    fn size(&self) -> (u32, u32) {
        (self.width(), self.height())
    }

    fn read(&self, area: Rect) -> Result<Vec<u8>, GrabError> {
        Frame::read_area(self, area)
    }
}

impl Feed for FrameSource {
    type Shot = Frame;

    fn next(&mut self, timeout: Duration) -> Result<Option<Frame>, GrabError> {
        FrameSource::next(self, timeout)
    }
}
