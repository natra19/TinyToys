//! A recorder, its windows and its messages as plain values.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tt_core::capture::record::stop::StopReason;
use tt_win::record::video::{Kept, Outcome};

use super::super::{Face, Message, Post, RecordView, Taken};
use crate::flow::Monitor;
use crate::record::gif::{Gif, Slot};
use crate::record::making::tests::{Encoder, FakePictures};
use crate::record::tape::{Finished, Format, Order, Report, StartError, Status, Studio, Take};

/// What the fakes saw, and how they behave.
#[derive(Default)]
pub(crate) struct Deck {
    pub(crate) lines: Vec<String>,
    pub(crate) orders: Vec<Order>,
    pub(crate) face: Option<Face>,
    pub(crate) countdown: Option<u32>,
    pub(crate) running: bool,
    pub(crate) fail: Option<StartError>,
    pub(crate) unavailable: bool,
    pub(crate) washed_out: bool,
    pub(crate) status: Status,
    pub(crate) taken: Taken,
    /// What a finish comes to; `Saved` unless set.
    pub(crate) finished: Option<Finished>,
    pub(crate) no_countdown: bool,
    pub(crate) no_bar: bool,
    /// How the recorder reports.
    pub(crate) report: Option<crate::record::tape::Post>,
    /// The pictures of the GIF that records.
    pub(crate) gif: Option<Slot>,
    pub(crate) encoder: Encoder,
}

#[derive(Clone, Default)]
pub(crate) struct Shared(Arc<Mutex<Deck>>);

impl Shared {
    pub(crate) fn get(&self) -> MutexGuard<'_, Deck> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn line(&self, text: impl Into<String>) {
        self.get().lines.push(text.into());
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.get().lines.clone()
    }

    /// The GIF recorder ends; nothing is left of a discarded one.
    pub(crate) fn end_gif(&self, reason: StopReason) {
        let (report, slot) = {
            let deck = self.get();
            (deck.report.clone(), deck.gif.clone())
        };
        let (report, pictures) = (report.expect("a recording"), slot.expect("a GIF"));
        if reason == StopReason::Discard {
            drop(pictures.take());
        }
        report(Report::GifEnded(Gif {
            reason,
            duration: Duration::from_secs(12),
            dropped: 0,
            warnings: Vec::new(),
            pictures,
        }));
    }

    /// The recorder ends, saved unless said otherwise.
    pub(crate) fn end(&self, reason: StopReason, kept: Kept) {
        let report = self.get().report.clone().expect("a recording");
        report(Report::Ended(Outcome {
            reason,
            kept,
            duration: Duration::from_secs(42),
            dropped: 0,
        }));
    }
}

pub(crate) fn saved() -> Kept {
    Kept::Saved {
        path: PathBuf::from(r"C:\Users\x\Videos\TinyToys\Recording 2026-12-29 14-20-05.mp4"),
        bytes: 8_808_038,
    }
}

pub(crate) struct FakeStudio(pub(crate) Shared);

impl Studio for FakeStudio {
    fn available(&self) -> bool {
        !self.0.get().unavailable
    }

    fn start(
        &self,
        order: &Order,
        post: crate::record::tape::Post,
    ) -> Result<Box<dyn Take>, StartError> {
        let mut deck = self.0.get();
        deck.orders.push(order.clone());
        deck.lines.push("start".to_owned());
        if let Some(error) = deck.fail {
            return Err(error);
        }
        deck.report = Some(post);
        deck.gif = matches!(order.format, Format::Gif { .. }).then(|| {
            let slot = Slot::default();
            slot.put(Box::new(FakePictures(deck.encoder.clone())));
            slot
        });
        Ok(Box::new(FakeTake(self.0.clone())))
    }
}

struct FakeTake(Shared);

impl Take for FakeTake {
    fn pause(&self) {
        self.0.line("pause");
    }

    fn resume(&self) {
        self.0.line("resume");
    }

    fn status(&self) -> Status {
        self.0.get().status
    }

    fn washed_out(&self) -> bool {
        self.0.get().washed_out
    }

    fn gif(&self) -> Option<Slot> {
        self.0.get().gif.clone()
    }

    fn finish(self: Box<Self>, reason: StopReason) -> Finished {
        self.0.line(format!("finish {reason:?}"));
        self.0.get().finished.unwrap_or(Finished::Saved)
    }
}

pub(crate) struct FakeView(pub(crate) Shared);

impl RecordView for FakeView {
    fn countdown(&mut self, left: Option<u32>, _: &Order, _: &[Monitor]) -> bool {
        let mut deck = self.0.get();
        if deck.no_countdown && left.is_some() {
            return false;
        }
        deck.countdown = left;
        true
    }

    fn escape(&mut self, held: bool) {
        self.0
            .line(if held { "escape held" } else { "escape free" });
    }

    fn running(&mut self, on: bool) -> Taken {
        let mut deck = self.0.get();
        deck.running = on;
        deck.taken
    }

    fn show(&mut self, face: &Face, _: &Order, _: &[Monitor]) -> bool {
        let mut deck = self.0.get();
        if deck.no_bar {
            return false;
        }
        deck.face = Some(face.clone());
        true
    }
}

impl Drop for FakeView {
    fn drop(&mut self) {
        let mut deck = self.0.get();
        deck.face = None;
        deck.countdown = None;
        deck.running = false;
        deck.lines.push("view gone".to_owned());
    }
}

/// The messages of the recording's threads, waiting to be handled.
pub(crate) fn inbox() -> (Post, Receiver<Message>) {
    let (send, receive) = mpsc::channel();
    let send = Mutex::new(send);
    let post: Post = Arc::new(move |message| {
        let send = send.lock().unwrap_or_else(PoisonError::into_inner);
        // The test is over when nobody listens.
        let _ = send.send(message);
    });
    (post, receive)
}

/// The next message, which a thread may still be about to send.
#[track_caller]
pub(crate) fn next(inbox: &Receiver<Message>) -> Message {
    inbox
        .recv_timeout(Duration::from_secs(10))
        .expect("a message")
}

/// Waits for a line that a thread of the recording writes.
#[track_caller]
pub(crate) fn wait_line(deck: &Shared, line: &str) {
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !deck.lines().iter().any(|l| l == line) {
        assert!(std::time::Instant::now() < until, "no `{line}`");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn folder() -> &'static Path {
    Path::new(r"C:\rec")
}
