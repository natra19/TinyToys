use tempfile::TempDir;

use super::*;
use crate::record::fixtures::{DAY_START_MS, record};

const NOON: i64 = DAY_START_MS + DAY_MS / 2;

fn file(day: i64, size: u64) -> DayFile {
    DayFile {
        day: Day(day),
        size,
    }
}

/// One record at noon of each of the days up to today.
fn store_of(days: i64) -> (TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut store = Store::new(dir.path().to_owned());
    for back in (0..days).rev() {
        store
            .append(&[record(NOON - back * DAY_MS, 1.0)])
            .expect("append");
    }
    (dir, store)
}

fn days_kept(store: &Store) -> Vec<i64> {
    let today = Day::of(NOON).0;
    let files = store.files().expect("files");
    files.iter().map(|file| today - file.day.0).collect()
}

fn seconds(seconds: i64) -> Duration {
    Duration::from_secs(seconds.unsigned_abs())
}

#[test]
fn whole_days_older_than_the_kept_time_are_deleted() {
    let (_dir, mut store) = store_of(10);

    let report = Retention::default()
        .apply(&mut store, NOON, seconds(0), 7)
        .expect("apply");

    assert_eq!(report.deleted, 2);
    assert_eq!(days_kept(&store), [7, 6, 5, 4, 3, 2, 1, 0]);
}

#[test]
fn the_oldest_files_go_first_above_the_size_cap() {
    let files = [file(1, 40), file(2, 40), file(3, 40), file(4, 40)];

    assert_eq!(plan(&files, Day(4), Some(30), 100), [Day(1), Day(2)]);
    assert_eq!(plan(&files, Day(4), None, 160), []);
    assert_eq!(plan(&files, Day(4), None, 100), [Day(1), Day(2)]);
    // Age and size together do not delete more than needed.
    assert_eq!(plan(&files, Day(4), Some(2), 100), [Day(1), Day(2)]);
}

#[test]
fn a_clock_that_jumps_forward_deletes_nothing_for_age() {
    let (_dir, mut store) = store_of(3);
    let mut retention = Retention::default();
    retention
        .apply(&mut store, NOON, seconds(0), 1)
        .expect("apply");
    assert_eq!(days_kept(&store), [1, 0]);

    // A minute later the clock says a year has passed.
    for later in [60, 120] {
        retention
            .apply(&mut store, NOON + 365 * DAY_MS, seconds(later), 1)
            .expect("apply");
        assert_eq!(days_kept(&store), [1, 0]);
    }
    // After a restart the clock is believed.
    Retention::default()
        .apply(&mut store, NOON + 365 * DAY_MS, seconds(0), 1)
        .expect("apply");
    assert!(days_kept(&store).is_empty());
}

#[test]
fn time_that_really_passed_is_not_a_jump() {
    let (_dir, mut store) = store_of(2);
    let mut retention = Retention::default();
    retention.observe(NOON, seconds(0));

    retention
        .apply(&mut store, NOON + 3 * DAY_MS, seconds(3 * 86_400), 1)
        .expect("apply");

    assert!(days_kept(&store).is_empty());
}

#[test]
fn a_clock_set_back_deletes_nothing_newer() {
    let (_dir, mut store) = store_of(3);
    let mut retention = Retention::default();
    retention.observe(NOON, seconds(0));

    retention
        .apply(&mut store, NOON - 30 * DAY_MS, seconds(60), 1)
        .expect("apply");

    assert_eq!(days_kept(&store), [2, 1, 0]);
}
