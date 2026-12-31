use super::*;

fn history(interval: u64, seconds: &[u64]) -> (Instant, History) {
    let start = Instant::now();
    let mut history = History::new(Duration::from_secs(interval));
    for second in seconds {
        history.push(start + Duration::from_secs(*second), Some(*second as f64));
    }
    (start, history)
}

fn values(history: &History, now: Instant) -> Vec<Vec<f64>> {
    history
        .runs(now)
        .iter()
        .map(|run| run.iter().map(|point| point.value).collect())
        .collect()
}

fn later(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

#[test]
fn a_missed_sample_leaves_a_gap_at_every_interval() {
    for interval in [1, 2, 5] {
        let at = [0, interval, 3 * interval, 4 * interval];
        let (start, history) = history(interval, &at);
        assert_eq!(values(&history, later(start, 4 * interval)).len(), 2);
    }
}

#[test]
fn a_pause_and_an_unreadable_value_break_the_line() {
    let (start, mut history) = history(1, &[0, 1]);
    history.interrupt();
    history.push(later(start, 2), Some(2.0));
    history.push(later(start, 3), None);
    history.push(later(start, 4), Some(4.0));
    assert_eq!(
        values(&history, later(start, 4)),
        [vec![0.0, 1.0], vec![2.0], vec![4.0]]
    );
}

#[test]
fn only_the_last_minute_is_kept() {
    let seconds: Vec<u64> = (0..100).collect();
    let (start, history) = history(1, &seconds);
    let runs = values(&history, later(start, 99));
    assert_eq!(runs[0].first(), Some(&39.0));
    assert_eq!(runs[0].len(), 61);
    assert!(values(&history, later(start, 500)).is_empty());
}

#[test]
fn stats_cover_the_values_and_current_is_the_latest_sample() {
    let (start, mut history) = history(1, &[2, 3, 7]);
    let stats = history.stats(later(start, 7)).expect("values");
    assert_eq!((stats.lowest, stats.highest), (2.0, 7.0));
    assert_eq!(stats.average, 4.0);
    assert_eq!(stats.current, Some(7.0));
    history.push(later(start, 8), None);
    assert_eq!(
        history.stats(later(start, 8)).expect("values").current,
        None
    );
    assert_eq!(History::new(Duration::from_secs(1)).stats(start), None);
}

#[test]
fn reading_a_point_finds_the_sample_near_that_age_or_nothing() {
    let (start, history) = history(1, &[0, 1, 2, 20]);
    let now = later(start, 20);
    let point = history
        .at_age(now, Duration::from_secs(19))
        .expect("sample");
    assert_eq!(point.value, 1.0);
    assert_eq!(history.at_age(now, Duration::from_secs(10)), None);
}

#[test]
fn the_axis_rounds_up_to_one_two_or_five() {
    for (max, top) in [
        (0.0, 1.0),
        (1.0, 1.0),
        (1.5, 2.0),
        (3.2, 5.0),
        (5.1, 10.0),
        (10.0, 10.0),
        (101.0, 200.0),
        (4_000_000.0, 5_000_000.0),
    ] {
        assert_eq!(axis_max(max), top, "{max}");
    }
}
