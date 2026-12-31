use super::*;
use crate::record::{Record, Totals};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

fn record(time_ms: i64, cpu: f32) -> Record {
    Record {
        time_ms,
        totals: Totals {
            cpu_percent: Some(cpu),
            ..Totals::default()
        },
        processes: Vec::new(),
    }
}

/// Records every 10 s of the hour before `NOW`, the oldest day being theirs.
fn loaded(records: Vec<Record>, oldest_day_ms: i64) -> Loaded {
    Loaded {
        timeline: Timeline::new(records),
        unreadable: false,
        oldest_day_ms: Some(oldest_day_ms),
    }
}

fn hour() -> Vec<Record> {
    (0..360)
        .map(|at| {
            record(
                NOW - HOUR + (at + 1) * 10_000,
                if at == 100 { 95.0 } else { 20.0 },
            )
        })
        .collect()
}

fn shown(records: Vec<Record>) -> State {
    let mut state = State::new(NOW);
    state.width = 360;
    let (_, request) = state.wanted(NOW).expect("a first load");
    let oldest = records.first().map_or(NOW, |r| r.time_ms);
    let day = oldest.div_euclid(DAY_MS) * DAY_MS;
    assert_eq!(state.take(request, loaded(records, day), NOW), Taken::Shown);
    state
}

#[test]
fn it_loads_the_range_with_a_margin_once() {
    let mut state = State::new(NOW);
    let (span, _) = state.wanted(NOW).expect("a load");
    assert_eq!(span.to_ms, NOW);
    assert_eq!(span.from_ms, NOW - HOUR - HOUR / 4 - MAX_STEP_MS);
    // one at a time
    assert_eq!(state.wanted(NOW), None);
    assert_eq!(shown(hour()).wanted(NOW), None);
}

#[test]
fn an_answer_to_an_older_load_is_ignored() {
    let mut state = State::new(NOW);
    let (_, request) = state.wanted(NOW).expect("a load");
    assert_eq!(
        state.take(request + 1, loaded(hour(), 0), NOW),
        Taken::Stale
    );
    state.drop_data();
    assert_eq!(state.take(request, loaded(hour(), 0), NOW), Taken::Stale);
    assert!(state.data.is_none());
}

#[test]
fn a_longer_range_loads_and_zooming_far_in_lets_it_go() {
    let mut state = shown(hour());
    state.choose_preset(3, NOW);
    let (span, request) = state.wanted(NOW).expect("seven days");
    assert!(NOW - span.from_ms >= 7 * DAY_MS);
    state.take(request, loaded(hour(), NOW - 8 * DAY_MS), NOW);
    state.choose_preset(0, NOW);
    let (span, _) = state.wanted(NOW).expect("only the hour again");
    assert!(NOW - span.from_ms < 2 * HOUR);
}

#[test]
fn a_view_that_ends_now_follows_the_files_and_one_in_the_past_stays() {
    let mut state = shown(hour());
    state.files_changed(NOW + 60_000);
    assert_eq!(state.range.end_ms, NOW + 60_000);
    assert!(state.wanted(NOW + 60_000).is_some());
    let mut state = shown(hour());
    state.page(-1, NOW);
    let before = state.range;
    state.files_changed(NOW + 60_000);
    assert_eq!(state.range, before);
}

#[test]
fn pointing_moves_one_cursor_until_it_is_pinned() {
    let mut state = shown(hour());
    state.point(0.5);
    assert_eq!(state.cursor_column(), Some(180));
    state.pointer_left();
    assert_eq!(state.cursor, None);
    state.press(0.25);
    state.release(0.25);
    assert!(state.cursor.is_some_and(|c| c.pinned));
    state.point(0.9);
    state.pointer_left();
    assert_eq!(state.cursor_column(), Some(90));
    assert!(state.unpin());
    assert_eq!(state.cursor, None);
    assert!(!state.unpin());
}

#[test]
fn every_column_has_a_time_that_leads_back_to_it() {
    for width in [1, 7, 360, 977] {
        let mut state = State::new(NOW);
        state.width = width;
        for column in 0..width {
            state.point((f64::from(column) + 0.5) / f64::from(width));
            assert_eq!(state.cursor_column(), Some(column), "{width}");
        }
        state.point(1.0);
        assert_eq!(state.cursor_column(), Some(width - 1));
    }
}

#[test]
fn arrows_step_from_record_to_record() {
    let mut state = shown(hour());
    // ten minutes over 360 columns: six columns a record
    state.zoom(1.0 / 6.0, 1.0, NOW);
    let data = state.data.as_ref().expect("data");
    let columns = data.loaded.timeline.columns(state.range, state.width);
    state.step(-1, &columns);
    assert_eq!(state.cursor_column(), Some(359));
    let newest = columns[359].peak;
    state.step(-1, &columns);
    let before = columns[state.cursor_column().expect("column") as usize].peak;
    assert_eq!(before, newest.map(|at| at - 1));
    state.pin();
    state.step(1, &columns);
    assert!(state.cursor.is_some_and(|c| c.pinned));
}

#[test]
fn a_drag_pans_and_is_not_a_click() {
    let mut state = shown(hour());
    state.choose_preset(0, NOW);
    state.zoom(0.5, 1.0, NOW);
    state.press(0.2);
    state.drag(0.7, NOW);
    state.release(0.7);
    assert_eq!(state.cursor, None);
    assert_eq!(state.range.end_ms, NOW - HOUR / 4);
    // a tremble is a click
    state.press(0.2);
    state.drag(0.201, NOW);
    state.release(0.201);
    assert!(state.cursor.is_some());
}

#[test]
fn a_high_point_that_is_loaded_is_shown_and_pinned() {
    let mut state = shown(hour());
    assert_eq!(state.jump(-1, NOW), None);
    let cursor = state.cursor.expect("pinned");
    assert!(cursor.pinned);
    assert_eq!(cursor.time_ms, NOW - HOUR + 101 * 10_000);
    assert!(state.cursor_column().is_some());
}

#[test]
fn a_search_loads_a_day_at_a_time_back_to_the_oldest_and_gives_up() {
    let calm: Vec<Record> = (0..360)
        .map(|at| record(NOW - HOUR + at * 10_000, 20.0))
        .collect();
    let mut state = State::new(NOW);
    state.width = 360;
    let (_, request) = state.wanted(NOW).expect("load");
    let oldest = NOW - 2 * DAY_MS;
    state.take(request, loaded(calm, oldest), NOW);
    let (mut span, mut request) = state.jump(-1, NOW).expect("a day further");
    assert!(span.to_ms - span.from_ms < DAY_MS + 1);
    loop {
        match state.take(request, loaded(Vec::new(), oldest), NOW) {
            Taken::Again(next, again) => {
                assert!(next.to_ms < span.from_ms);
                (span, request) = (next, again);
            }
            taken => {
                assert_eq!(taken, Taken::NotFound);
                break;
            }
        }
    }
    assert_eq!(span.from_ms, oldest);
}

#[test]
fn a_high_found_further_back_moves_the_view_there() {
    let mut state = State::new(NOW);
    state.width = 360;
    let (_, request) = state.wanted(NOW).expect("load");
    let oldest = NOW - 2 * DAY_MS;
    state.take(request, loaded(Vec::new(), oldest), NOW);
    let (_, request) = state.jump(-1, NOW).expect("search");
    let then = NOW - DAY_MS;
    let taken = state.take(request, loaded(vec![record(then, 97.0)], oldest), NOW);
    assert_eq!(taken, Taken::Shown);
    assert_eq!(state.cursor.map(|c| c.time_ms), Some(then));
    assert_eq!(state.range.len_ms(), HOUR);
    assert!(state.cursor_column().is_some());
    assert!(state.wanted(NOW).is_some(), "the view there is loaded");
}

#[test]
fn home_loads_the_oldest_day_when_it_is_not_held() {
    let mut state = State::new(NOW);
    state.width = 360;
    let (_, request) = state.wanted(NOW).expect("load");
    let day = (NOW - 5 * DAY_MS).div_euclid(DAY_MS) * DAY_MS;
    state.take(request, loaded(hour(), day), NOW);
    let (span, request) = state.home(NOW).expect("the oldest day");
    assert_eq!(span.from_ms, day);
    let first = day + 12 * HOUR;
    state.take(request, loaded(vec![record(first, 1.0)], day), NOW);
    assert_eq!(state.range.start_ms, first);
}

#[test]
fn leaving_frees_the_records_and_keeps_the_range() {
    let mut state = shown(hour());
    state.choose_preset(1, NOW);
    let range = state.range;
    state.drop_data();
    assert!(state.data.is_none());
    assert_eq!(state.range, range);
    assert_eq!(state.preset(), Some(1));
}
