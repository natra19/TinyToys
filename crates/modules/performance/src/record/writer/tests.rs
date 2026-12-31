use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::record::fixtures;

#[derive(Default)]
struct Log {
    /// The times of the records of each successful append.
    batches: Vec<Vec<i64>>,
    attempts: usize,
    broken: bool,
    cleared: usize,
    retained: Vec<u32>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Log>>);

impl Disk for Fake {
    fn append(&mut self, records: &[Record]) -> Result<(), AppendError> {
        let mut log = self.0.borrow_mut();
        log.attempts += 1;
        if log.broken {
            return Err(AppendError {
                written: 0,
                cause: AppendCause::Io(io::ErrorKind::StorageFull.into()),
            });
        }
        log.batches
            .push(records.iter().map(|record| record.time_ms).collect());
        Ok(())
    }

    fn clear(&mut self) -> io::Result<DeleteReport> {
        self.0.borrow_mut().cleared += 1;
        Ok(DeleteReport::default())
    }

    fn retain(&mut self, _: &mut Retention, _: Now, days: u32) -> io::Result<DeleteReport> {
        self.0.borrow_mut().retained.push(days);
        Ok(DeleteReport::default())
    }
}

fn now(seconds: u64) -> Now {
    Now {
        wall_ms: i64::try_from(seconds).unwrap() * 1000,
        monotonic: Duration::from_secs(seconds),
    }
}

struct Rig {
    writer: Writer<Fake>,
    log: Rc<RefCell<Log>>,
    health: Arc<AtomicUsize>,
    watched: Watched,
}

fn rig() -> Rig {
    let fake = Fake::default();
    let watched = Watched::default();
    let health = Arc::new(AtomicUsize::new(0));
    let count = health.clone();
    *watched.health.lock().unwrap() = Some(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    Rig {
        log: fake.0.clone(),
        writer: Writer::new(fake, 7, Arc::default(), watched.clone()),
        health,
        watched,
    }
}

/// What the loop does: one record each 10 s, a write when it is due.
fn record(rig: &mut Rig, seconds: impl IntoIterator<Item = u64>) {
    for second in seconds {
        if rig
            .writer
            .due()
            .is_some_and(|due| due <= now(second).monotonic)
        {
            rig.writer.flush(now(second));
        }
        rig.writer
            .push(fixtures::record(now(second).wall_ms, 1.0), now(second));
    }
}

fn step(range: std::ops::Range<u64>) -> impl Iterator<Item = u64> {
    range.map(|n| n * 10)
}

#[test]
fn records_are_written_once_a_minute_and_nothing_held_means_no_timer() {
    let mut rig = rig();
    assert_eq!(rig.writer.due(), None);
    record(&mut rig, step(0..5));
    assert_eq!(rig.log.borrow().attempts, 0);
    assert_eq!(rig.writer.due(), Some(WRITE_AFTER));
    record(&mut rig, step(5..13));
    let sizes: Vec<usize> = rig.log.borrow().batches.iter().map(Vec::len).collect();
    assert_eq!(sizes, [5, 5]);
    rig.writer.flush(now(200));
    assert_eq!(rig.writer.due(), None);
}

#[test]
fn a_failing_disk_is_reported_once_retried_each_minute_and_holds_ten_minutes() {
    let mut rig = rig();
    rig.log.borrow_mut().broken = true;
    record(&mut rig, step(0..100));
    assert!(rig.watched.failed.load(Ordering::SeqCst));
    assert_eq!(rig.health.load(Ordering::SeqCst), 1);
    // one try at 50 s, then one a minute
    assert_eq!(rig.log.borrow().attempts, 16);

    rig.log.borrow_mut().broken = false;
    rig.writer.flush(now(1000));
    assert!(!rig.watched.failed.load(Ordering::SeqCst));
    assert_eq!(rig.health.load(Ordering::SeqCst), 2);
    let log = rig.log.borrow();
    assert_eq!(log.batches[0].len(), MAX_HELD);
    assert_eq!(log.batches[0][0], 400_000, "the oldest were dropped");
}

#[test]
fn clear_drops_what_is_held_so_that_it_does_not_come_back() {
    let mut rig = rig();
    record(&mut rig, step(0..3));
    assert!(rig.writer.clear());
    rig.writer.flush(now(100));
    let log = rig.log.borrow();
    assert_eq!((log.cleared, log.attempts), (1, 0));
}

#[test]
fn old_days_go_at_a_new_day_and_when_the_kept_days_change() {
    let mut rig = rig();
    record(&mut rig, [86_380, 86_390]);
    assert!(rig.log.borrow().retained.is_empty());
    record(&mut rig, [86_400, 86_410]);
    assert_eq!(rig.log.borrow().retained, [7]);
    rig.writer.keep(1, now(86_420));
    assert_eq!(rig.log.borrow().retained, [7, 1]);
}
