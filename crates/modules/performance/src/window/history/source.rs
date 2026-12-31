//! Where the History view gets its records. The real one is the module's history; it answers
//! on the UI thread through the function it was given.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use tt_core::convert::LocalTime;

use crate::record::ProcessUse;
use crate::record::service::History;
use crate::record::view_model::Timeline;
use crate::record::writer::Range;

/// Whether a load of these times is short enough to keep every process list.
pub(crate) fn keeps_processes(from_ms: i64, to_ms: i64) -> bool {
    to_ms - from_ms <= 86_400_000
}

pub(crate) struct Loaded {
    pub(crate) timeline: Timeline,
    pub(crate) unreadable: bool,
    /// The start of the oldest day there is a file of; `None` without files.
    pub(crate) oldest_day_ms: Option<i64>,
}

impl Loaded {
    /// Reads the range. A long one keeps no process lists.
    pub(crate) fn of(range: Range, keep_processes: bool) -> Self {
        let mut timeline = Timeline::builder(keep_processes);
        let unreadable = range
            .visit(&mut |record| timeline.push(record))
            .unwrap_or_else(|error| {
                tracing::warn!(kind = ?error.kind(), "couldn't read the history");
                true
            });
        Self {
            timeline: timeline.finish(),
            unreadable,
            oldest_day_ms: range.oldest_day_ms,
        }
    }
}

pub(crate) enum HistoryEvent {
    /// The answer to the load with this number.
    Loaded(u64, Loaded),
    /// The answer to the question with this number; empty when the record is not there.
    Moment(u64, Vec<ProcessUse>),
    /// Records were written, or files removed.
    FilesChanged,
    /// Whether saving works changed.
    Health,
    /// `false`: some files are left.
    Cleared(bool),
}

pub(crate) trait Archive {
    fn recording(&self) -> bool;
    fn save_failed(&self) -> bool;
    /// Answered later with [`HistoryEvent::Loaded`].
    fn load(&self, from_ms: i64, to_ms: i64, request: u64);
    /// The processes of the record at `time_ms`, answered later with
    /// [`HistoryEvent::Moment`].
    fn moment(&self, time_ms: i64, request: u64);
    /// Answered later with [`HistoryEvent::Cleared`].
    fn clear(&self);
    /// Whether [`HistoryEvent::FilesChanged`] is wanted.
    fn watch(&self, on: bool);
    fn now_ms(&self) -> i64;
    fn local(&self, time_ms: i64) -> Option<LocalTime>;
}

/// Carries an event from any thread to the window.
pub(crate) type Post = Arc<dyn Fn(HistoryEvent) + Send + Sync>;

pub(crate) struct Live {
    history: Rc<History>,
    post: Post,
}

impl Live {
    pub(crate) fn new(history: Rc<History>, post: Post) -> Self {
        Self { history, post }
    }
}

impl Archive for Live {
    fn recording(&self) -> bool {
        self.history.recording()
    }

    fn save_failed(&self) -> bool {
        self.history.save_failed()
    }

    fn load(&self, from_ms: i64, to_ms: i64, request: u64) {
        let post = self.post.clone();
        // the timeline is built on the thread that read, not on the UI thread
        self.history.load(
            from_ms,
            to_ms,
            Box::new(move |range| {
                let loaded = Loaded::of(range, keeps_processes(from_ms, to_ms));
                post(HistoryEvent::Loaded(request, loaded));
            }),
        );
    }

    fn moment(&self, time_ms: i64, request: u64) {
        let post = self.post.clone();
        self.history.peek(
            time_ms,
            time_ms,
            Box::new(move |range| {
                // of two written for one time the later one counts
                let mut processes = Vec::new();
                if let Err(error) = range.visit(&mut |record| processes = record.processes) {
                    tracing::warn!(kind = ?error.kind(), "couldn't read the history");
                }
                post(HistoryEvent::Moment(request, processes));
            }),
        );
    }

    fn clear(&self) {
        let post = self.post.clone();
        self.history
            .clear(Box::new(move |done| post(HistoryEvent::Cleared(done))));
    }

    fn watch(&self, on: bool) {
        let post = self.post.clone();
        self.history.on_files(on.then(|| {
            Arc::new(move || post(HistoryEvent::FilesChanged)) as Arc<dyn Fn() + Send + Sync>
        }));
    }

    fn now_ms(&self) -> i64 {
        (self.history.clock())().wall_ms
    }

    fn local(&self, time_ms: i64) -> Option<LocalTime> {
        let since = Duration::from_millis(u64::try_from(time_ms).ok()?);
        tt_win::clock::local_time(UNIX_EPOCH.checked_add(since)?)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.history.on_files(None);
    }
}
