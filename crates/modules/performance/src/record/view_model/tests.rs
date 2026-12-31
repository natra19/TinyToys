use super::range::{MAX_LEN_MS, MIN_LEN_MS, PRESETS_MS};
use super::*;
use crate::record::fixtures::{DAY_START_MS, record};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const T: i64 = DAY_START_MS;

fn range(start: i64, end: i64) -> TimeRange {
    TimeRange {
        start_ms: start,
        end_ms: end,
    }
}

/// One record each 10 s from `T + STEP_MS`, with these CPU values.
fn timeline(cpu: &[f32]) -> Timeline {
    let records = cpu.iter().zip(1..);
    Timeline::new(
        records
            .map(|(cpu, step)| record(T + step * STEP_MS, *cpu))
            .collect(),
    )
}

#[test]
fn a_column_holds_the_average_the_highest_and_the_busiest_record() {
    let timeline = timeline(&[10.0, 80.0, 30.0, 20.0, 40.0, 0.0, 50.0]);

    let columns = timeline.columns(range(T, T + 3 * MINUTE), 3);

    let first = &columns[0];
    let level = first.level(Series::Cpu).expect("level");
    assert_eq!((level.average, level.highest), (30.0, 80.0));
    assert_eq!(first.peak, Some(1));
    // The record at the minute holds the ten seconds before it.
    assert_eq!(first.records, 6);
    assert_eq!(first.span_ms, Some((T + 10_000, T + 60_000)));
    assert_eq!(columns[1].records, 1);
    assert_eq!(first.level(Series::Gpu), None);
    assert_eq!(first.memory_total_mb, Some(16_000));
}

#[test]
fn time_without_records_is_a_gap() {
    let mut records: Vec<Record> = (1..=6).map(|s| record(T + s * STEP_MS, 1.0)).collect();
    // Asleep from the first minute to the fifth.
    records.extend((31..=36).map(|s| record(T + s * STEP_MS, 1.0)));
    let timeline = Timeline::new(records);

    for width in [6, 600] {
        let columns = timeline.columns(range(T, T + 6 * MINUTE), width);
        let filled: Vec<bool> = columns.iter().map(|c| c.records > 0).collect();
        let at = |minutes: usize| filled[minutes * width as usize / 6];
        assert!(at(0) && at(5), "width {width}");
        assert!(!at(2) && !at(3) && !at(4), "width {width}");
        let gap = &columns[width as usize / 2];
        assert_eq!((gap.peak, gap.span_ms), (None, None));
        assert_eq!(gap.level(Series::Cpu), None);
    }
}

#[test]
fn zooming_in_leaves_no_holes_between_records() {
    // Samples that are a little late, as real ones are.
    let records = (0..60).map(|s| record(T + s * (STEP_MS + 300), 1.0));
    let timeline = Timeline::new(records.collect());

    let columns = timeline.columns(range(T, T + 10 * MINUTE), 900);

    assert!(columns.iter().all(|column| column.records > 0));
    assert!(columns.iter().all(|column| column.records <= 2));
}

#[test]
fn marks_start_at_ninety_percent() {
    let mut records = vec![record(T + STEP_MS, 89.99), record(T + MINUTE, 90.0)];
    records[0].totals.memory_used_mb = Some(14_400);
    records[1].totals.memory_used_mb = Some(14_399);
    let timeline = Timeline::new(records);

    let columns = timeline.columns(range(T, T + 100_000), 2);

    let cpu = |at: usize| columns[at].marks.high_cpu;
    let memory = |at: usize| columns[at].marks.high_memory;
    assert_eq!((cpu(0), memory(0)), (false, true));
    assert_eq!((cpu(1), memory(1)), (true, false));
    assert_eq!(Marks::of(&Totals::default()), Marks::default());
}

#[test]
fn high_jumps_go_from_stretch_to_stretch() {
    let timeline = timeline(&[95.0, 99.0, 91.0, 5.0, 5.0, 92.0, 5.0, 96.0]);
    let time = |index: usize| timeline.records()[index].time_ms;

    assert_eq!(timeline.next_high(T), Some(1));
    assert_eq!(timeline.next_high(time(1)), Some(5));
    assert_eq!(timeline.next_high(time(5)), Some(7));
    assert_eq!(timeline.next_high(time(7)), None);
    assert_eq!(timeline.previous_high(time(7)), Some(5));
    assert_eq!(timeline.previous_high(time(5)), Some(1));
    assert_eq!(timeline.previous_high(time(1)), None);
}

#[test]
fn the_later_written_record_of_a_slot_is_shown() {
    // The clock was set back after the first three.
    let written = vec![
        record(T + 10_000, 1.0),
        record(T + 20_000, 2.0),
        record(T + 30_000, 3.0),
        record(T + 21_000, 4.0),
        record(T + 31_000, 5.0),
    ];

    let timeline = Timeline::new(written);

    let shown: Vec<Option<f32>> = timeline
        .records()
        .iter()
        .map(|r| r.totals().cpu_percent)
        .collect();
    assert_eq!(shown, [Some(1.0), Some(4.0), Some(5.0)]);
    assert_eq!(timeline.oldest_ms(), Some(T + 10_000));
}

#[test]
fn zoom_keeps_the_time_under_the_pointer_within_its_limits() {
    let now = T + 100 * HOUR;
    let view = TimeRange::ending(now - 10 * HOUR, 4 * HOUR);

    let closer = view.zoom(0.5, 0.25, now);
    assert_eq!(closer.len_ms(), 2 * HOUR);
    assert_eq!(closer.time_at(0.25), view.time_at(0.25));

    assert_eq!(view.zoom(1e-9, 0.5, now).len_ms(), MIN_LEN_MS);
    let widest = view.zoom(1e9, 0.5, now);
    assert_eq!((widest.len_ms(), widest.end_ms), (MAX_LEN_MS, now));
    assert_eq!(PRESETS_MS[0], HOUR);
}

#[test]
fn pan_stops_at_the_oldest_record_and_at_now() {
    let now = T + 100 * HOUR;
    let oldest = T;
    let view = TimeRange::ending(now, HOUR);

    assert_eq!(view.pan(HOUR, oldest, now), view);
    assert_eq!(view.pan(-HOUR / 2, oldest, now).end_ms, now - HOUR / 2);
    assert_eq!(view.pan(-1_000 * HOUR, oldest, now).start_ms, oldest);
    assert_eq!(view.home(oldest, now).start_ms, oldest);
    assert_eq!(view.home(oldest, now).latest(now), view);
    // Less data than the range: nothing to pan to.
    assert_eq!(view.pan(-HOUR, now - MINUTE, now), view);
}

#[test]
fn a_jump_outside_the_view_centres_it() {
    let now = T + 100 * HOUR;
    let view = TimeRange::ending(now, HOUR);

    assert_eq!(view.showing(now - MINUTE, now), view);
    assert_eq!(view.showing(T + 10 * HOUR, now).time_at(0.5), T + 10 * HOUR);
    assert_eq!(view.showing(now + HOUR, now), view);
}

#[test]
fn an_empty_range_or_width_draws_nothing() {
    let timeline = timeline(&[1.0]);

    assert!(timeline.columns(range(T, T + HOUR), 0).is_empty());
    let columns = timeline.columns(range(T + HOUR, T + 2 * HOUR), 5);
    assert!(columns.iter().all(|column| column.records == 0));
}

#[test]
fn thirty_days_without_process_lists_stay_small() {
    let records = 30 * 24 * 360;
    let mut builder = Timeline::builder(false);
    for at in 0..records {
        builder.push(Record {
            time_ms: at * STEP_MS,
            // every hour a short high stretch
            totals: Totals {
                cpu_percent: Some(if at % 360 < 3 { 95.0 } else { 20.0 }),
                ..Totals::default()
            },
            processes: Vec::new(),
        });
    }
    let held = builder.finish().held_bytes();
    assert!(held < 20 << 20, "{held} bytes");
    println!("30 days held: {held} bytes");
}

#[test]
fn packing_keeps_the_values_and_lists_only_when_asked() {
    let totals = Totals {
        cpu_percent: Some(99.99),
        memory_used_mb: Some(15_100),
        memory_total_mb: Some(16_077),
        disk_active_percent: None,
        disk_read_bytes_per_s: Some(9 << 20),
        disk_write_bytes_per_s: Some(0),
        receive_bytes_per_s: None,
        send_bytes_per_s: Some(125_000_000),
        gpu_percent: Some(0.01),
    };
    let record = Record {
        time_ms: STEP_MS,
        totals,
        processes: Vec::new(),
    };
    let mut builder = Timeline::builder(false);
    builder.push(record.clone());
    let short = builder.finish();
    assert_eq!(short.records()[0].totals(), totals);
    assert_eq!(short.records()[0].processes(), None);
    let full = Timeline::new(vec![record]);
    assert_eq!(full.records()[0].processes(), Some(&[][..]));
}
