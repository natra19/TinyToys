//! Reads the fragments as the sink adds them, to learn how long it made the samples.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use tt_core::capture::record::fragments::{video_run, video_timescale};
use tt_core::capture::record::grid::Grid;

/// The boxes read are headers of a few kilobytes; anything larger is not one of them.
const MAX_BOX: u64 = 1 << 20;

pub(super) struct FileWatch {
    file: File,
    /// Where the next box begins.
    at: u64,
    timescale: Option<u32>,
}

impl FileWatch {
    pub(super) fn open(path: &Path) -> Option<Self> {
        let file = File::open(path)
            .inspect_err(|error| tracing::warn!(%error, "the recording cannot be watched"))
            .ok()?;
        Some(Self {
            file,
            at: 0,
            timescale: None,
        })
    }

    /// Tells `grid` about every fragment completed since the last call.
    pub(super) fn report(&mut self, grid: &mut Grid) {
        // A read that fails only means less is known; it is tried again.
        while let Ok(true) = self.next(grid) {}
    }

    fn next(&mut self, grid: &mut Grid) -> io::Result<bool> {
        let length = self.file.metadata()?.len();
        if self.at + 8 > length {
            return Ok(false);
        }
        let mut head = [0; 8];
        self.file.seek(SeekFrom::Start(self.at))?;
        self.file.read_exact(&mut head)?;
        let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        if size < 8 || self.at + size > length {
            return Ok(false);
        }
        if matches!(&head[4..], b"moov" | b"moof") && size <= MAX_BOX {
            let mut body = vec![0; size as usize - 8];
            self.file.read_exact(&mut body)?;
            if &head[4..] == b"moov" {
                self.timescale = video_timescale(&body);
            } else if let (Some(scale), Some((count, units))) = (self.timescale, video_run(&body)) {
                let slots = (u128::from(units) * u128::from(grid.rate()) + u128::from(scale / 2))
                    / u128::from(scale);
                grid.stored(count, u64::try_from(slots).unwrap_or(u64::MAX));
            }
        }
        self.at += size;
        Ok(true)
    }
}
