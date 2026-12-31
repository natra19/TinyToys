//! The history as the UI thread sees it: recording on and off, and the requests of the
//! settings page and the History view. Every call returns at once; the work is done on the
//! writer thread. While recording is off a request has a thread of its own for as long as it
//! takes.

use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::Record;
use super::retention::Retention;
use super::store::Store;
use super::writer::{self, Clock, Listener, Message, Range, Watched, Writer};

/// The longest a quit waits for the last write.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// Where the recorder puts its records.
pub(crate) struct Feed(Sender<Message>);

impl Feed {
    pub(crate) fn record(&self, record: Record) {
        // fails only after the writer was stopped, when the record is not wanted
        drop(self.0.send(Message::Record(record)));
    }
}

struct Recording {
    messages: Sender<Message>,
    finished: Receiver<()>,
}

/// Lives as long as the app.
pub(crate) struct History {
    clock: Clock,
    retention: Arc<Mutex<Retention>>,
    watched: Watched,
    dir: RefCell<Option<PathBuf>>,
    keep_days: Cell<u32>,
    recording: RefCell<Option<Recording>>,
    /// The thread started last. The next one waits for it, so that there is never more than
    /// one writer.
    last: RefCell<Option<JoinHandle<()>>>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(writer::system_clock())
    }
}

impl History {
    pub(crate) fn new(clock: Clock) -> Self {
        Self {
            clock,
            retention: Arc::default(),
            watched: Watched::default(),
            dir: RefCell::new(None),
            keep_days: Cell::new(7),
            recording: RefCell::new(None),
            last: RefCell::new(None),
        }
    }

    pub(crate) fn clock(&self) -> Clock {
        self.clock.clone()
    }

    pub(crate) fn set_dir(&self, dir: PathBuf) {
        *self.dir.borrow_mut() = Some(dir);
    }

    /// Applies at once while recording; else with the next start or load.
    pub(crate) fn set_keep_days(&self, days: u32) {
        if self.keep_days.replace(days) != days
            && let Some(recording) = self.recording.borrow().as_ref()
        {
            drop(recording.messages.send(Message::Keep(days)));
        }
    }

    pub(crate) fn recording(&self) -> bool {
        self.recording.borrow().is_some()
    }

    pub(crate) fn save_failed(&self) -> bool {
        self.recording() && self.watched.failed.load(Ordering::SeqCst)
    }

    /// Told on the writer thread when [`History::save_failed`] changes.
    pub(crate) fn on_health(&self, listener: Option<Listener>) {
        *lock(&self.watched.health) = listener;
    }

    /// Told on the writer thread when the files changed: a batch, a clear, old days removed.
    pub(crate) fn on_files(&self, listener: Option<Listener>) {
        *lock(&self.watched.files) = listener;
    }

    /// Starts the writer and removes old days.
    pub(crate) fn start(&self) -> io::Result<Feed> {
        self.stop();
        let (messages, finished) = self.spawn()?;
        drop(messages.send(Message::Keep(self.keep_days.get())));
        let feed = Feed(messages.clone());
        *self.recording.borrow_mut() = Some(Recording { messages, finished });
        Ok(feed)
    }

    /// The writer writes what it holds and ends, without anyone waiting.
    pub(crate) fn stop(&self) {
        drop(self.end());
    }

    /// As [`History::stop`], waiting a short while for the write.
    pub(crate) fn stop_and_wait(&self) {
        if let Some(finished) = self.end()
            && finished.recv_timeout(STOP_WAIT).is_err()
        {
            tracing::warn!("the history writer is left to finish");
        }
    }

    fn end(&self) -> Option<Receiver<()>> {
        let recording = self.recording.borrow_mut().take()?;
        drop(recording.messages.send(Message::Stop));
        Some(recording.finished)
    }

    /// The bytes on disk.
    pub(crate) fn size(&self, reply: Box<dyn FnOnce(u64) + Send>) {
        self.request(Message::Size(reply));
    }

    /// `false`: some files are left.
    pub(crate) fn clear(&self, reply: Box<dyn FnOnce(bool) + Send>) {
        self.request(Message::Clear(reply));
    }

    /// Removes old days, writes what is held and reads the records from `from_ms` to
    /// `to_ms`; only the day files of that range are read. The answer comes on another
    /// thread, and not at all without a history folder.
    pub(crate) fn load(&self, from_ms: i64, to_ms: i64, reply: Box<dyn FnOnce(Range) + Send>) {
        self.request(Message::Load {
            from_ms,
            to_ms,
            reply,
        });
    }

    /// As [`History::load`] without writing first, for a record that was loaded before.
    pub(crate) fn peek(&self, from_ms: i64, to_ms: i64, reply: Box<dyn FnOnce(Range) + Send>) {
        self.request(Message::Peek {
            from_ms,
            to_ms,
            reply,
        });
    }

    fn request(&self, message: Message) {
        if let Some(recording) = self.recording.borrow().as_ref() {
            drop(recording.messages.send(message));
            return;
        }
        match self.spawn() {
            // the sender is dropped here, so the thread ends after this message
            Ok((messages, _)) => drop(messages.send(message)),
            Err(error) => tracing::warn!(kind = ?error.kind(), "history thread not started"),
        }
    }

    fn spawn(&self) -> io::Result<(Sender<Message>, Receiver<()>)> {
        let dir = self
            .dir
            .borrow()
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no history folder"))?;
        let writer = Writer::new(
            Store::new(dir.clone()),
            self.keep_days.get(),
            self.retention.clone(),
            self.watched.clone(),
        );
        let (messages, queue) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let clock = self.clock.clone();
        let before = self.last.borrow_mut().take();
        let thread = thread::Builder::new()
            .name("performance-history".into())
            .spawn(move || {
                if let Some(before) = before {
                    // a panic there was logged by the thread itself
                    let _ = before.join();
                }
                writer::run(writer, dir, &queue, &clock);
                // nobody waits unless the app quits
                let _ = done.send(());
            })?;
        *self.last.borrow_mut() = Some(thread);
        Ok((messages, finished))
    }
}

fn lock(listener: &Mutex<Option<Listener>>) -> std::sync::MutexGuard<'_, Option<Listener>> {
    listener.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
