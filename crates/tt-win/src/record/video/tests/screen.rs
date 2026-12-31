//! A generated screen in place of the capture.

use std::thread;
use std::time::Duration;

use tt_core::capture::Rect;

use crate::grab::GrabError;
use crate::record::video::feed::{Feed, Shot};
use crate::record::video::mf::clock;

/// Blue, green, red.
pub(crate) const RED: [u8; 3] = [0, 0, 255];
pub(crate) const BLUE: [u8; 3] = [255, 0, 0];

pub(super) fn solid((width, height): (u32, u32), [b, g, r]: [u8; 3]) -> Vec<u8> {
    [b, g, r, 255].repeat(width as usize * height as usize)
}

/// Changes at 60 Hz for `busy`: red for the first half, then blue; then it stays as it is.
pub(crate) struct Screen {
    pub(crate) size: (u32, u32),
    pub(crate) busy: Duration,
    /// After this the frames have another size.
    pub(super) resized: Option<Duration>,
    start: Option<Duration>,
    sent: Duration,
}

impl Screen {
    pub(crate) fn new(size: (u32, u32), busy: Duration) -> Self {
        Self {
            size,
            busy,
            resized: None,
            start: None,
            sent: Duration::ZERO,
        }
    }
}

pub(crate) struct Still {
    time: Duration,
    size: (u32, u32),
    colour: [u8; 3],
}

impl Shot for Still {
    fn time(&self) -> Duration {
        self.time
    }

    fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The colour with a white 16 x 16 mark at (7, 5) of the frame.
    fn read(&self, area: Rect) -> Result<Vec<u8>, GrabError> {
        let mut frame = solid(self.size, self.colour);
        for y in 5..21 {
            let row = (y * self.size.0 as usize + 7) * 4;
            frame[row..row + 16 * 4].fill(255);
        }
        let row = self.size.0 as usize * 4;
        Ok((area.top()..area.bottom())
            .flat_map(|y| {
                let from = y as usize * row + area.left() as usize * 4;
                frame[from..from + area.width as usize * 4].iter().copied()
            })
            .collect())
    }
}

impl Feed for Screen {
    type Shot = Still;

    fn next(&mut self, timeout: Duration) -> Result<Option<Still>, GrabError> {
        const REFRESH: Duration = Duration::from_millis(16);
        if self.start.is_some() {
            thread::sleep(timeout.min(REFRESH));
        }
        let now = clock();
        let start = *self.start.get_or_insert(now);
        let shown = now - start;
        let resized = self.resized.is_some_and(|at| shown >= at);
        if shown > self.busy && !resized || now - self.sent < REFRESH {
            return Ok(None);
        }
        self.sent = now;
        Ok(Some(Still {
            time: now,
            size: if resized {
                (self.size.0 / 2, self.size.1)
            } else {
                self.size
            },
            colour: if shown < self.busy / 2 { RED } else { BLUE },
        }))
    }
}
