use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicI64, AtomicUsize};

use super::*;
use crate::record::fixtures;
use crate::record::writer::Now;

const WAIT: Duration = Duration::from_secs(10);
/// 2026-12-29 in UTC, in milliseconds.
const NOON: i64 = 1_798_545_600_000;
const DAY: i64 = 86_400_000;

/// Wall time and monotonic time both set by the test.
fn history(dir: &Path) -> (History, Arc<AtomicI64>) {
    let passed = Arc::new(AtomicI64::new(0));
    let of_clock = passed.clone();
    let history = History::new(Arc::new(move || {
        let passed = of_clock.load(Ordering::SeqCst);
        Now {
            wall_ms: NOON + passed,
            monotonic: Duration::from_millis(passed.unsigned_abs()),
        }
    }));
    history.set_dir(dir.to_owned());
    (history, passed)
}

fn load(history: &History, from_ms: i64, to_ms: i64) -> Range {
    let (done, answer) = mpsc::channel();
    history.load(
        from_ms,
        to_ms,
        Box::new(move |range| done.send(range).unwrap()),
    );
    answer.recv_timeout(WAIT).unwrap()
}

fn count(history: &History) -> usize {
    load(history, 0, i64::MAX / 2).read().unwrap().records.len()
}

fn clear(history: &History) -> bool {
    let (done, answer) = mpsc::channel();
    history.clear(Box::new(move |ok| done.send(ok).unwrap()));
    answer.recv_timeout(WAIT).unwrap()
}

fn files(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, Iterator::count)
}

#[test]
fn nothing_is_made_before_something_is_recorded() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join("history");
    let (history, _) = history(&dir);
    assert!(history.last.borrow().is_none(), "no thread while off");
    history.start().unwrap();
    history.stop_and_wait();
    assert!(!dir.exists());
}

#[test]
fn a_stop_writes_what_is_held_and_takes_nothing_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let (history, _) = history(folder.path());
    let feed = history.start().unwrap();
    feed.record(fixtures::record(NOON, 1.0));
    history.stop_and_wait();
    feed.record(fixtures::record(NOON + 10_000, 1.0));
    assert_eq!(count(&history), 1);
    assert!(!history.recording());
}

#[test]
fn a_load_has_the_records_not_yet_written_and_reads_only_the_range() {
    let folder = tempfile::tempdir().unwrap();
    let (history, _) = history(folder.path());
    let feed = history.start().unwrap();
    feed.record(fixtures::record(NOON - DAY, 1.0));
    feed.record(fixtures::record(NOON, 1.0));
    let range = load(&history, NOON - 1000, NOON + 1000);
    assert_eq!(range.read().unwrap().records.len(), 1);
    assert_eq!(range.oldest_day_ms, Some((NOON - DAY) / DAY * DAY));
    history.stop_and_wait();
}

#[test]
fn clear_while_recording_leaves_only_what_comes_after() {
    let folder = tempfile::tempdir().unwrap();
    let (history, _) = history(folder.path());
    let feed = history.start().unwrap();
    feed.record(fixtures::record(NOON, 1.0));
    assert_eq!(count(&history), 1);
    feed.record(fixtures::record(NOON + 10_000, 1.0));
    assert!(clear(&history));
    assert_eq!(files(folder.path()), 0);
    feed.record(fixtures::record(NOON + 20_000, 1.0));
    assert_eq!(count(&history), 1);
    history.stop_and_wait();
}

#[test]
fn shorter_retention_applies_at_once_while_recording() {
    let folder = tempfile::tempdir().unwrap();
    let (history, _) = history(folder.path());
    let feed = history.start().unwrap();
    feed.record(fixtures::record(NOON - 3 * DAY, 1.0));
    feed.record(fixtures::record(NOON, 1.0));
    assert_eq!(count(&history), 2);
    history.set_keep_days(1);
    history.stop_and_wait();
    assert_eq!(files(folder.path()), 1);
}

#[test]
fn a_locked_file_is_reported_and_written_once_it_is_free() {
    let folder = tempfile::tempdir().unwrap();
    let (history, passed) = history(folder.path());
    let changes = Arc::new(AtomicUsize::new(0));
    let of_listener = changes.clone();
    history.on_health(Some(Arc::new(move || {
        of_listener.fetch_add(1, Ordering::SeqCst);
    })));
    let feed = history.start().unwrap();
    let path = folder.path().join("2026-12-29.tth");
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(&path)
        .unwrap();
    feed.record(fixtures::record(NOON, 1.0));
    // a load asks for a write; the file cannot be read either
    assert!(load(&history, 0, i64::MAX / 2).read().unwrap().unreadable);
    assert!(history.save_failed());
    drop(lock);
    passed.store(60_000, Ordering::SeqCst);
    assert_eq!(count(&history), 1);
    assert!(!history.save_failed());
    assert_eq!(changes.load(Ordering::SeqCst), 2);
    history.stop_and_wait();
}

#[test]
fn a_read_only_file_pauses_saving_without_losing_the_records() {
    let folder = tempfile::tempdir().unwrap();
    let (history, _) = history(folder.path());
    let feed = history.start().unwrap();
    feed.record(fixtures::record(NOON, 1.0));
    assert_eq!(count(&history), 1);
    let path = folder.path().join("2026-12-29.tth");
    let mut rights = fs::metadata(&path).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(&path, rights.clone()).unwrap();
    feed.record(fixtures::record(NOON + 10_000, 1.0));
    assert_eq!(count(&history), 1);
    assert!(history.save_failed());
    #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
    rights.set_readonly(false);
    fs::set_permissions(&path, rights).unwrap();
    assert_eq!(count(&history), 2);
    history.stop_and_wait();
}

#[test]
fn a_second_writer_on_the_folder_does_not_break_the_day() {
    let folder = tempfile::tempdir().unwrap();
    let (first, _) = history(folder.path());
    let (second, _) = history(folder.path());
    let (a, b) = (first.start().unwrap(), second.start().unwrap());
    for step in 0..4 {
        let (feed, history) = if step % 2 == 0 {
            (&a, &first)
        } else {
            (&b, &second)
        };
        feed.record(fixtures::record(NOON + step * 10_000, 1.0));
        count(history);
    }
    let loaded = load(&first, 0, i64::MAX / 2).read().unwrap();
    assert_eq!((loaded.records.len(), loaded.unreadable), (4, false));
    first.stop_and_wait();
    second.stop_and_wait();
}

#[test]
fn the_size_is_that_of_the_files_also_while_off() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("2026-12-29.tth"), [0; 123]).unwrap();
    let (history, _) = history(folder.path());
    let (done, answer) = mpsc::channel();
    history.size(Box::new(move |size| done.send(size).unwrap()));
    assert_eq!(answer.recv_timeout(WAIT).unwrap(), 123);
}

/// The real sampler and the recorder for some minutes: what they cost.
/// `TT_RECORD_SECONDS` (default 180); reads this PC's counters and process list, writes only
/// into a new temporary folder.
#[test]
#[ignore = "takes minutes"]
fn cost_of_recording_on_this_pc() {
    use crate::record::sample::{Recorder, demand};
    use crate::sampler::{Consumer, Hub, Order};
    use std::cell::RefCell;

    let seconds: u64 = std::env::var("TT_RECORD_SECONDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(180);
    let own = || {
        let mut snapshot = tt_win::process::Snapshot::default();
        let list = snapshot.take_plain().unwrap();
        let me = list
            .into_iter()
            .find(|p| p.identity.pid == std::process::id())
            .unwrap();
        (me.cpu_ticks as f64 / 1e7, me.handles, me.threads)
    };
    let folder = tempfile::tempdir().unwrap();
    let history = History::default();
    history.set_dir(folder.path().to_owned());
    let before = own();

    let feed = history.start().unwrap();
    let hub = Hub::windows();
    let recorder = RefCell::new(Recorder::default());
    let clock = history.clock();
    let taken = Arc::new(AtomicUsize::new(0));
    let count_of_sink = taken.clone();
    hub.join(
        Consumer::Recorder,
        Box::new(move |sample| {
            if let Some(record) = recorder.borrow_mut().take(&sample, clock().wall_ms) {
                count_of_sink.fetch_add(1, Ordering::SeqCst);
                feed.record(record);
            }
        }),
    )
    .unwrap();
    hub.send(Order::Watch(
        Consumer::Recorder,
        demand(),
        crate::record::STEP,
    ));
    // after the first sample: the sources are open
    thread::sleep(Duration::from_secs(12));
    let warm = own();
    thread::sleep(Duration::from_secs(seconds));
    let after = own();
    hub.leave(Consumer::Recorder);
    history.stop_and_wait();

    let (done, answer) = mpsc::channel();
    history.size(Box::new(move |size| done.send(size).unwrap()));
    let bytes = answer.recv_timeout(WAIT).unwrap();
    let records = taken.load(Ordering::SeqCst);
    let loaded = load(&history, 0, i64::MAX / 2).read().unwrap();
    let with = |value: fn(&crate::record::Totals) -> bool| {
        loaded.records.iter().filter(|r| value(&r.totals)).count()
    };
    println!(
        "measured {seconds} s after warm-up; records {records}, on disk {}; bytes {bytes} \
         ({} per record); CPU s: start-up {:.3}, then {:.3}; handles start {} warm {} end {}; \
         threads start {} warm {} end {}; with cpu {} memory {} disk {} network {} gpu {}; \
         processes per record {:?}",
        loaded.records.len(),
        bytes / (records.max(1) as u64),
        warm.0 - before.0,
        after.0 - warm.0,
        before.1,
        warm.1,
        after.1,
        before.2,
        warm.2,
        after.2,
        with(|t| t.cpu_percent.is_some()),
        with(|t| t.memory_used_mb.is_some()),
        with(|t| t.disk_active_percent.is_some()),
        with(|t| t.receive_bytes_per_s.is_some()),
        with(|t| t.gpu_percent.is_some()),
        loaded
            .records
            .iter()
            .map(|r| r.processes.len())
            .take(5)
            .collect::<Vec<_>>(),
    );
    assert!(records > 0 && loaded.records.len() == records);
}
