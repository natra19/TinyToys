//! The small picture of the panel: the rows that came in, newest at the bottom, scaled to the
//! strip's width. The capture tells how many rows it has but hands out no pixels, so they are
//! read from the screen on a thread of their own.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use tt_core::capture::{Picture, Rect};

/// The rows of the strip that are kept.
pub(crate) struct Strip {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    /// Rows of the long picture already in it.
    seen: u32,
}

impl Strip {
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height,
            bgra: Vec::new(),
            seen: 0,
        }
    }

    /// Adds what `view` shows of the rows up to `rows`: its bottom. `false` when nothing is
    /// new.
    pub(crate) fn push(&mut self, view: &Picture, rows: u32) -> bool {
        if rows <= self.seen || view.width() == 0 {
            return false;
        }
        let scaled = |n: u32| u64::from(n) * u64::from(self.width) / u64::from(view.width());
        let take = (rows - self.seen).min(view.height());
        // Whole rows of the strip, so that nothing is lost to rounding over many steps.
        let out = (scaled(rows) - scaled(rows - take)) as u32;
        self.seen = rows;
        if out == 0 {
            return false;
        }
        let top = view.height() - take;
        let stride = view.width() as usize * 4;
        for y in 0..out {
            let row = top + (u64::from(y) * u64::from(take) / u64::from(out)) as u32;
            let line = &view.bgra()[row as usize * stride..][..stride];
            for x in 0..self.width {
                let from = u64::from(x) * u64::from(view.width()) / u64::from(self.width);
                self.bgra.extend_from_slice(&line[from as usize * 4..][..4]);
            }
        }
        let keep = self.width as usize * 4 * self.height as usize;
        let drop = self.bgra.len().saturating_sub(keep);
        self.bgra.drain(..drop);
        true
    }

    /// `None` while it is empty.
    pub(crate) fn picture(&self) -> Option<Picture> {
        let rows = self.bgra.len() / (self.width as usize * 4);
        let rows = u32::try_from(rows).ok().filter(|&n| n > 0)?;
        Picture::new(self.width, rows, self.bgra.clone())
    }
}

/// The thread that reads the screen for the strip. Dropping it joins the thread.
pub(crate) struct Thumbnails {
    rows: Option<Sender<u32>>,
    thread: Option<JoinHandle<()>>,
}

fn run(received: &Receiver<u32>, region: Rect, mut strip: Strip, post: &(dyn Fn(Picture) + Send)) {
    while let Ok(mut rows) = received.recv() {
        while let Ok(newer) = received.try_recv() {
            rows = newer;
        }
        match tt_win::grab::region(region) {
            Ok(view) => {
                if strip.push(&view, rows)
                    && let Some(picture) = strip.picture()
                {
                    post(picture);
                }
            }
            Err(error) => tracing::debug!(%error, "no small picture"),
        }
    }
}

impl Thumbnails {
    /// `size` of the strip in physical pixels.
    pub(crate) fn start(
        region: Rect,
        size: (u32, u32),
        post: impl Fn(Picture) + Send + 'static,
    ) -> Self {
        let (rows, received) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("tt-scroll-thumbnail".into())
            .spawn(move || run(&received, region, Strip::new(size.0, size.1), &post));
        let thread = thread
            .inspect_err(|error| tracing::warn!(%error, "no small picture"))
            .ok();
        Self {
            rows: Some(rows),
            thread,
        }
    }

    pub(crate) fn rows(&self, rows: u32) {
        if let Some(sender) = &self.rows {
            // Fails only when the thread is gone, and then there is no small picture.
            let _ = sender.send(rows);
        }
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.rows = None;
        if let Some(thread) = self.thread.take() {
            // A panic has been printed by the hook; there is nothing to add.
            let _ = thread.join();
        }
    }
}
