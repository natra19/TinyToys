//! The `performance-history` thread, the only one that changes the day files. It holds the
//! records for up to a minute and appends them together; with none held it has no timer.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::Record;
use super::day::Day;
use super::retention::Retention;
use super::store::{AppendCause, AppendError, DeleteReport, Store};

/// From the first record held to its write: with a record every 10 s, one write a minute.
pub(crate) const WRITE_AFTER: Duration = Duration::from_secs(50);
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Ten minutes of records; the oldest go first.
pub(crate) const MAX_HELD: usize = 60;
const MS_PER_DAY: i64 = 86_400_000;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Now {
    /// UTC, milliseconds since 1970.
    pub(crate) wall_ms: i64,
    /// Since a fixed moment; it goes on during sleep.
    pub(crate) monotonic: Duration,
}

pub(crate) type Clock = Arc<dyn Fn() -> Now + Send + Sync>;
pub(crate) type Listener = Arc<dyn Fn() + Send + Sync>;

pub(crate) fn system_clock() -> Clock {
    let origin = Instant::now();
    Arc::new(move || Now {
        wall_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_millis()).ok())
            .unwrap_or(0),
        monotonic: origin.elapsed(),
    })
}

/// What the writer needs of the folder.
pub(crate) trait Disk {
    fn append(&mut self, records: &[Record]) -> Result<(), AppendError>;
    fn clear(&mut self) -> io::Result<DeleteReport>;
    fn retain(
        &mut self,
        retention: &mut Retention,
        now: Now,
        keep_days: u32,
    ) -> io::Result<DeleteReport>;
}

impl Disk for Store {
    fn append(&mut self, records: &[Record]) -> Result<(), AppendError> {
        Store::append(self, records)
    }

    fn clear(&mut self) -> io::Result<DeleteReport> {
        Store::clear(self)
    }

    fn retain(
        &mut self,
        retention: &mut Retention,
        now: Now,
        keep_days: u32,
    ) -> io::Result<DeleteReport> {
        retention.apply(self, now.wall_ms, now.monotonic, keep_days)
    }
}

/// What the writer shares with its owner.
#[derive(Clone, Default)]
pub(crate) struct Watched {
    /// The last write failed.
    pub(crate) failed: Arc<AtomicBool>,
    /// Told when `failed` changes.
    pub(crate) health: Arc<Mutex<Option<Listener>>>,
    /// Told when the files changed: a batch, or a clear.
    pub(crate) files: Arc<Mutex<Option<Listener>>>,
}

fn tell(listener: &Mutex<Option<Listener>>) {
    let listener = listener
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if let Some(listener) = listener {
        listener();
    }
}

/// The records not yet written, and when to try.
pub(crate) struct Writer<D> {
    disk: D,
    keep_days: u32,
    retention: Arc<Mutex<Retention>>,
    watched: Watched,
    held: Vec<Record>,
    /// Monotonic; `None` while nothing is held.
    due: Option<Duration>,
    /// Of the last record.
    day: Option<Day>,
}

impl<D: Disk> Writer<D> {
    pub(crate) fn new(
        disk: D,
        keep_days: u32,
        retention: Arc<Mutex<Retention>>,
        watched: Watched,
    ) -> Self {
        Self {
            disk,
            keep_days,
            retention,
            watched,
            held: Vec::new(),
            due: None,
            day: None,
        }
    }

    pub(crate) fn due(&self) -> Option<Duration> {
        self.due
    }

    pub(crate) fn push(&mut self, record: Record, now: Now) {
        let day = Day(record.time_ms.div_euclid(MS_PER_DAY));
        self.retention().observe(now.wall_ms, now.monotonic);
        self.held.push(record);
        if self.held.len() > MAX_HELD {
            self.held.remove(0);
        }
        self.due.get_or_insert(now.monotonic + WRITE_AFTER);
        if self.day.replace(day).is_some_and(|before| before != day) {
            self.retain(now);
        }
    }

    /// Writes what is held. After a failure the rest is kept for the next try.
    pub(crate) fn flush(&mut self, now: Now) {
        self.due = None;
        if self.held.is_empty() {
            return;
        }
        match self.disk.append(&self.held) {
            Ok(()) => {
                self.held.clear();
                self.set_failed(false, None);
                tell(&self.watched.files);
            }
            Err(AppendError { written, cause }) => {
                self.held.drain(..written.min(self.held.len()));
                self.due = Some(now.monotonic + RETRY_AFTER);
                self.set_failed(true, Some(&cause));
            }
        }
    }

    /// Drops what is held and every day file. `false`: something is left.
    pub(crate) fn clear(&mut self) -> bool {
        self.held.clear();
        self.due = None;
        let cleared = match self.disk.clear() {
            Ok(report) => report.failed == 0,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "couldn't clear the history");
                false
            }
        };
        self.set_failed(false, None);
        tell(&self.watched.files);
        cleared
    }

    pub(crate) fn keep(&mut self, keep_days: u32, now: Now) {
        self.keep_days = keep_days;
        self.retain(now);
    }

    pub(crate) fn retain(&mut self, now: Now) {
        let retention = self.retention.clone();
        let mut retention = retention.lock().unwrap_or_else(PoisonError::into_inner);
        match self.disk.retain(&mut retention, now, self.keep_days) {
            Ok(report) if report.deleted > 0 => tell(&self.watched.files),
            Ok(_) => {}
            Err(error) => tracing::warn!(kind = ?error.kind(), "couldn't remove old history"),
        }
    }

    fn retention(&self) -> std::sync::MutexGuard<'_, Retention> {
        self.retention
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Logs and reports only a change, so that a lasting failure is one line.
    fn set_failed(&self, failed: bool, cause: Option<&AppendCause>) {
        if self.watched.failed.swap(failed, Ordering::SeqCst) == failed {
            return;
        }
        match cause {
            Some(AppendCause::Io(error)) => {
                tracing::warn!(kind = ?error.kind(), "couldn't save the history");
            }
            Some(AppendCause::Foreign) => {
                tracing::warn!("couldn't save the history: today's file is not ours");
            }
            None => tracing::info!("the history is saved again"),
        }
        tell(&self.watched.health);
    }
}

/// A range of the history, read by whoever gets it, on the thread it is given on.
pub(crate) struct Range {
    store: Store,
    from_ms: i64,
    to_ms: i64,
    /// The start of the oldest day there is a file of.
    pub(crate) oldest_day_ms: Option<i64>,
}

impl Range {
    #[cfg(test)]
    pub(crate) fn read(&self) -> io::Result<super::store::Loaded> {
        self.store.read(self.from_ms, self.to_ms)
    }

    /// See [`Store::visit`].
    pub(crate) fn visit(&self, each: &mut dyn FnMut(Record)) -> io::Result<bool> {
        self.store.visit(self.from_ms, self.to_ms, each)
    }
}

pub(crate) enum Message {
    Record(Record),
    Keep(u32),
    Clear(Box<dyn FnOnce(bool) + Send>),
    Size(Box<dyn FnOnce(u64) + Send>),
    Load {
        from_ms: i64,
        to_ms: i64,
        reply: Box<dyn FnOnce(Range) + Send>,
    },
    /// As `Load`, for records known to be on disk: nothing is written or removed first.
    Peek {
        from_ms: i64,
        to_ms: i64,
        reply: Box<dyn FnOnce(Range) + Send>,
    },
    /// Writes what is held and ends.
    Stop,
}

/// Returns after [`Message::Stop`] or when the channel is disconnected, having written what
/// was held.
pub(crate) fn run(
    mut writer: Writer<Store>,
    dir: PathBuf,
    messages: &Receiver<Message>,
    clock: &Clock,
) {
    loop {
        let message = match writer.due() {
            None => match messages.recv() {
                Ok(message) => Some(message),
                Err(_) => break,
            },
            Some(due) => match messages.recv_timeout(due.saturating_sub(clock().monotonic)) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        if matches!(message, Some(Message::Stop)) {
            break;
        }
        let done = catch_unwind(AssertUnwindSafe(|| {
            handle(&mut writer, &dir, message, clock());
        }));
        if done.is_err() {
            tracing::error!("the history writer failed");
        }
    }
    writer.flush(clock());
    if !writer.held.is_empty() {
        tracing::warn!(records = writer.held.len(), "history records are lost");
    }
    // the next writer starts without this one's failure
    writer.watched.failed.store(false, Ordering::SeqCst);
}

fn handle(writer: &mut Writer<Store>, dir: &std::path::Path, message: Option<Message>, now: Now) {
    match message {
        // the minute is over
        None => writer.flush(now),
        Some(Message::Record(record)) => {
            writer.push(record, now);
            if writer.due().is_some_and(|due| due <= now.monotonic) {
                writer.flush(now);
            }
        }
        Some(Message::Keep(days)) => writer.keep(days, now),
        Some(Message::Clear(reply)) => reply(writer.clear()),
        Some(Message::Size(reply)) => {
            reply(Store::new(dir.to_owned()).total_size().unwrap_or(0));
        }
        Some(Message::Load {
            from_ms,
            to_ms,
            reply,
        }) => {
            writer.retain(now);
            writer.flush(now);
            read(dir.to_owned(), from_ms, to_ms, reply);
        }
        Some(Message::Peek {
            from_ms,
            to_ms,
            reply,
        }) => read(dir.to_owned(), from_ms, to_ms, reply),
        // taken care of by the loop
        Some(Message::Stop) => {}
    }
}

/// On a thread of its own: a long read must not keep a stop waiting.
fn read(dir: PathBuf, from_ms: i64, to_ms: i64, reply: Box<dyn FnOnce(Range) + Send>) {
    let spawned = thread::Builder::new()
        .name("performance-history-read".into())
        .spawn(move || {
            let store = Store::new(dir);
            let oldest = store.files().ok().and_then(|files| files.first().copied());
            reply(Range {
                store,
                from_ms,
                to_ms,
                oldest_day_ms: oldest.map(|file| file.day.0 * MS_PER_DAY),
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(kind = ?error.kind(), "history not read");
    }
}

#[cfg(test)]
mod tests;
