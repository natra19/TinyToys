use std::time::Instant;

use tempfile::TempDir;

use super::*;
use crate::record::fixtures::{DAY_MS, DAY_START_MS, record};
use crate::record::view_model::Timeline;
use crate::record::view_model::range::{MAX_LEN_MS, TimeRange};

const FIRST: &str = "2026-12-29.tth";

fn store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::new(dir.path().join("history"));
    (dir, store)
}

fn all(store: &Store) -> Loaded {
    store.read(0, i64::MAX / 2).expect("read")
}

fn times(loaded: &Loaded) -> Vec<i64> {
    loaded.records.iter().map(|r| r.time_ms).collect()
}

#[test]
fn nothing_is_created_before_the_first_record() {
    let (dir, mut store) = store();

    store.append(&[]).expect("append");
    assert_eq!(store.total_size().expect("size"), 0);
    assert!(all(&store).records.is_empty());
    assert_eq!(store.clear().expect("clear"), DeleteReport::default());

    assert!(!dir.path().join("history").exists());
}

#[test]
fn a_batch_goes_into_the_file_of_each_utc_day() {
    let (dir, mut store) = store();
    let next = DAY_START_MS + DAY_MS;
    let batch = [record(next - 1, 1.0), record(next, 2.0)];

    store.append(&batch).expect("append");
    store.append(&[record(next + 10_000, 3.0)]).expect("append");

    let history = dir.path().join("history");
    assert!(history.join(FIRST).is_file());
    assert!(history.join("2026-12-30.tth").is_file());
    let loaded = all(&store);
    assert!(!loaded.unreadable);
    assert_eq!(loaded.records[..2], batch);
    assert_eq!(times(&loaded), [next - 1, next, next + 10_000]);
    assert_eq!(times(&store.read(next, next).expect("read")), [next]);
}

#[test]
fn a_torn_tail_is_cut_and_appending_goes_on() {
    let (dir, mut store) = store();
    let path = dir.path().join("history").join(FIRST);
    store.append(&[record(DAY_START_MS, 1.0)]).expect("append");
    let good = fs::read(&path).expect("read");

    for tail in [&[7u8, 0, 0, 0, 1, 2][..], &[0xff; 30]] {
        fs::write(&path, [good.as_slice(), tail].concat()).expect("write");
        // A new writer, as after a crash.
        let mut store = Store::new(dir.path().join("history"));
        assert_eq!(all(&store).records.len(), 1);

        let later = record(DAY_START_MS + 10_000, 2.0);
        store.append(std::slice::from_ref(&later)).expect("append");

        let loaded = all(&store);
        assert_eq!(times(&loaded), [DAY_START_MS, later.time_ms]);
        assert!(!loaded.unreadable);
    }
}

#[test]
fn a_file_of_an_unknown_version_is_not_touched_or_shown() {
    let (dir, mut store) = store();
    let history = dir.path().join("history");
    fs::create_dir_all(&history).expect("dir");
    let mut newer = format::header().to_vec();
    newer[4] = 9;
    newer.extend_from_slice(b"from a later version");
    fs::write(history.join(FIRST), &newer).expect("write");
    let next = record(DAY_START_MS + DAY_MS, 1.0);
    store.append(std::slice::from_ref(&next)).expect("append");

    let error = store
        .append(&[next.clone(), record(DAY_START_MS, 2.0)])
        .expect_err("foreign file");

    assert!(matches!(error.cause, AppendCause::Foreign));
    assert_eq!(error.written, 1);
    assert_eq!(fs::read(history.join(FIRST)).expect("read"), newer);
    let loaded = all(&store);
    assert!(loaded.unreadable);
    assert_eq!(loaded.records.len(), 2);
}

#[test]
fn a_file_that_is_too_large_is_left_alone() {
    let (dir, mut store) = store();
    let history = dir.path().join("history");
    fs::create_dir_all(&history).expect("dir");
    let file = File::create(history.join(FIRST)).expect("create");
    file.set_len(MAX_FILE_BYTES + 1).expect("grow");

    let error = store.append(&[record(DAY_START_MS, 1.0)]);

    assert!(error.is_err());
    assert!(all(&store).unreadable);
    assert_eq!(store.total_size().expect("size"), MAX_FILE_BYTES + 1);
}

#[test]
fn a_file_deleted_between_appends_starts_again_with_its_names() {
    let (dir, mut store) = store();
    store.append(&[record(DAY_START_MS, 1.0)]).expect("append");
    fs::remove_file(dir.path().join("history").join(FIRST)).expect("remove");

    let later = record(DAY_START_MS + 10_000, 2.0);
    store.append(std::slice::from_ref(&later)).expect("append");

    assert_eq!(all(&store).records, [later]);
}

#[test]
fn only_day_files_are_counted_and_cleared() {
    let (dir, mut store) = store();
    let history = dir.path().join("history");
    store.append(&[record(DAY_START_MS, 1.0)]).expect("append");
    let size = store.total_size().expect("size");
    let others = [
        "2026-12-29.tth.bak",
        "2026-2-1.tth",
        "2026-02-30.tth",
        "+2026-12-29.tth",
        "notes.txt",
    ];
    for name in others {
        fs::write(history.join(name), b"keep").expect("write");
    }
    fs::create_dir(history.join("2026-12-28.tth")).expect("dir");

    assert_eq!(store.total_size().expect("size"), size);
    let report = store.clear().expect("clear");

    assert_eq!((report.deleted, report.failed), (1, 0));
    assert!(others.iter().all(|name| history.join(name).is_file()));
    assert!(history.join("2026-12-28.tth").is_dir());
    assert!(all(&store).records.is_empty());
}

#[cfg(windows)]
#[test]
fn clear_reports_what_could_not_be_deleted() {
    use std::os::windows::fs::OpenOptionsExt;

    let (dir, mut store) = store();
    let batch = [
        record(DAY_START_MS, 1.0),
        record(DAY_START_MS + DAY_MS, 1.0),
    ];
    store.append(&batch).expect("append");
    let held = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.path().join("history").join(FIRST))
        .expect("hold");

    let report = store.clear().expect("clear");
    drop(held);

    assert_eq!((report.deleted, report.failed), (1, 1));
}

/// Run alone, in release: prints the cost of 30 days.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_thirty_days() {
    let (_dir, mut store) = store();
    let steps = 30 * DAY_MS / crate::record::STEP_MS;
    for day in (0..steps).collect::<Vec<_>>().chunks(8_640) {
        let batch: Vec<Record> = day.iter().map(|&step| typical(step)).collect();
        store.append(&batch).expect("append");
    }
    let size = store.total_size().expect("size");

    let started = Instant::now();
    let loaded = all(&store);
    let read = started.elapsed();
    let timeline = Timeline::new(loaded.records);
    let built = started.elapsed() - read;
    let now = DAY_START_MS + 30 * DAY_MS;
    let columns = timeline.columns(TimeRange::ending(now, MAX_LEN_MS), 900);
    let aggregated = started.elapsed() - read - built;

    println!(
        "records {} size {size} B ({} per day) read {read:?} timeline {built:?} columns {aggregated:?}",
        timeline.records().len(),
        size / 30,
    );
    assert_eq!(columns.len(), 900);
}

/// Eight busy names out of sixty, and values of ordinary size.
fn typical(step: i64) -> Record {
    let mut record = record(
        DAY_START_MS + step * crate::record::STEP_MS,
        (step % 97) as f32,
    );
    let totals = &mut record.totals;
    totals.disk_active_percent = Some((step % 31) as f32);
    totals.disk_read_bytes_per_s = Some((step % 1_000) as u64 * 4_096);
    totals.disk_write_bytes_per_s = Some((step % 700) as u64 * 4_096);
    totals.receive_bytes_per_s = Some((step % 500) as u64 * 1_500);
    totals.send_bytes_per_s = Some((step % 300) as u64 * 1_500);
    totals.gpu_percent = Some((step % 53) as f32);
    record.processes = (0..8)
        .map(|at| {
            let name = format!("process-{}.exe", (step / 30 + at * 7) % 60);
            crate::record::fixtures::process(&name, (step % 13) as f32, 300 + at as u32 * 50)
        })
        .collect();
    record
}
