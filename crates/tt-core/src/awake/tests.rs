use super::*;

/// Seconds since the epoch of a UTC date and time.
fn at(year: u16, month: u8, day: u8, hour: u8, minute: u8) -> i64 {
    civil_seconds(LocalTime {
        year,
        month,
        day,
        hour,
        minute,
        second: 0,
    })
}

fn utc(seconds: i64) -> SystemTime {
    instant(seconds).expect("after 1970")
}

/// The inverse of `civil_seconds`, by counting: good enough for a fake zone.
fn civil(seconds: i64) -> LocalTime {
    let mut year = 1970;
    let mut month = 1;
    let mut day = 1;
    while at(year + 1, 1, 1, 0, 0) <= seconds {
        year += 1;
    }
    while month < 12 && at(year, month + 1, 1, 0, 0) <= seconds {
        month += 1;
    }
    while at(year, month, day, 0, 0) + DAY <= seconds {
        day += 1;
    }
    let of_day = seconds - at(year, month, day, 0, 0);
    LocalTime {
        year,
        month,
        day,
        hour: (of_day / 3600) as u8,
        minute: (of_day / 60 % 60) as u8,
        second: (of_day % 60) as u8,
    }
}

/// Central European rules of 2026: +1, and +2 from 29 March 01:00 UTC to 25 October 01:00 UTC.
fn berlin(time: SystemTime) -> Option<LocalTime> {
    let seconds = i64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let summer = (at(2026, 3, 29, 1, 0)..at(2026, 10, 25, 1, 0)).contains(&seconds);
    Some(civil(seconds + if summer { 7200 } else { 3600 }))
}

fn zulu(time: SystemTime) -> Option<LocalTime> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    Some(civil(i64::try_from(since.as_secs()).ok()?))
}

fn now<'a>(seconds: i64, local: &'a dyn Fn(SystemTime) -> Option<LocalTime>) -> Now<'a> {
    Now {
        boot_ms: 1_000_000,
        utc: utc(seconds),
        local,
    }
}

fn until(hour: u8, minute: u8) -> Mode {
    Mode::Until {
        time: TimeOfDay::new(hour, minute).expect("time"),
    }
}

fn end_of(mode: Mode, seconds: i64, local: &dyn Fn(SystemTime) -> Option<LocalTime>) -> SystemTime {
    match Plan::start(mode, now(seconds, local)).expect("plan").end {
        Some(End::Wall(end)) => end,
        other => panic!("no wall end: {other:?}"),
    }
}

#[test]
fn the_civil_calendar_counts_from_1970() {
    assert_eq!(at(1970, 1, 1, 0, 0), 0);
    assert_eq!(at(2000, 3, 1, 0, 0), 951_868_800);
    assert_eq!(at(2026, 12, 26, 0, 0), 1_798_243_200);
}

#[test]
fn until_is_today_or_tomorrow() {
    let noon = at(2026, 6, 15, 12, 0);
    assert_eq!(
        end_of(until(18, 0), noon, &zulu),
        utc(at(2026, 6, 15, 18, 0))
    );
    assert_eq!(end_of(until(9, 0), noon, &zulu), utc(at(2026, 6, 16, 9, 0)));
    assert_eq!(end_of(until(0, 0), noon, &zulu), utc(at(2026, 6, 16, 0, 0)));
}

#[test]
fn the_current_minute_means_tomorrow() {
    let noon = at(2026, 6, 15, 12, 0);
    for seconds in [noon, noon + 30] {
        assert_eq!(end_of(until(12, 0), seconds, &zulu), utc(noon + DAY));
    }
    assert_eq!(end_of(until(12, 0), noon - 1, &zulu), utc(noon));
}

#[test]
fn until_crosses_midnight_and_the_year() {
    let late = at(2026, 12, 31, 23, 59);
    assert_eq!(end_of(until(0, 0), late, &zulu), utc(at(2027, 1, 1, 0, 0)));
    // 23:30 in Berlin is 22:30 UTC
    let evening = at(2026, 1, 10, 22, 30);
    assert_eq!(
        end_of(until(0, 15), evening, &berlin),
        utc(at(2026, 1, 10, 23, 15))
    );
}

#[test]
fn a_skipped_time_moves_forward_by_the_gap() {
    // 29 March 2026: 02:00 becomes 03:00, so 02:30 is 03:30
    let before = at(2026, 3, 28, 23, 0);
    assert_eq!(
        end_of(until(2, 30), before, &berlin),
        utc(at(2026, 3, 29, 1, 30))
    );
    let shown = Plan::start(until(2, 30), now(before, &berlin)).expect("plan");
    assert_eq!(
        shown.status(now(before, &berlin)),
        "Keeping awake until 03:30"
    );
}

#[test]
fn a_repeated_time_is_the_first_one_still_ahead() {
    // 25 October 2026: 02:30 is at 00:30 and again at 01:30 UTC
    let (first, second) = (at(2026, 10, 25, 0, 30), at(2026, 10, 25, 1, 30));
    let evening = at(2026, 10, 24, 20, 0);
    assert_eq!(end_of(until(2, 30), evening, &berlin), utc(first));
    assert_eq!(end_of(until(2, 30), first + 60, &berlin), utc(second));
    assert_eq!(
        end_of(until(2, 30), second + 60, &berlin),
        utc(at(2026, 10, 26, 1, 30))
    );
}

#[test]
fn a_duration_ignores_the_wall_clock() {
    let start = now(at(2026, 6, 15, 12, 0), &zulu);
    let plan = Plan::start(Mode::For { minutes: 30 }, start).expect("plan");
    let jumped = Now {
        boot_ms: start.boot_ms + 60_000,
        utc: utc(at(2030, 1, 1, 0, 0)),
        local: &zulu,
    };
    assert_eq!(plan.remaining(jumped), Some(Duration::from_secs(29 * 60)));
    // sleep is part of the boot clock
    let slept = Now {
        boot_ms: start.boot_ms + 31 * 60_000,
        ..start
    };
    assert!(plan.expired(slept));
}

#[test]
fn until_follows_the_wall_clock() {
    let start = now(at(2026, 6, 15, 12, 0), &zulu);
    let plan = Plan::start(until(13, 0), start).expect("plan");
    let back = now(at(2026, 6, 15, 11, 0), &zulu);
    assert_eq!(plan.remaining(back), Some(Duration::from_secs(2 * 3600)));
    assert!(plan.expired(now(at(2026, 6, 15, 13, 0), &zulu)));
    assert!(!plan.expired(now(at(2026, 6, 15, 12, 59), &zulu)));
}

#[test]
fn modes_without_an_end_never_expire() {
    let start = now(at(2026, 6, 15, 12, 0), &zulu);
    for mode in [Mode::Off, Mode::Indefinite] {
        let plan = Plan::start(mode, start).expect("plan");
        assert_eq!(plan.remaining(start), None);
        assert!(!plan.expired(start));
    }
}

#[test]
fn time_left_is_rounded_up() {
    let start = now(at(2026, 6, 15, 12, 0), &zulu);
    let plan = Plan::start(Mode::For { minutes: 120 }, start).expect("plan");
    let after = |milliseconds: u64| Now {
        boot_ms: start.boot_ms + milliseconds,
        ..start
    };
    let status = |ms| plan.status(after(ms));
    assert_eq!(status(0), "Keeping awake, 2 h left");
    assert_eq!(status(1), "Keeping awake, 2 h left");
    assert_eq!(status(60_000), "Keeping awake, 1 h 59 min left");
    assert_eq!(status(78 * 60_000), "Keeping awake, 42 min left");
    assert_eq!(status(120 * 60_000 - 1), "Keeping awake, 1 min left");
    assert_eq!(plan.countdown(after(0)), "Keeping awake, 2:00:00 left");
    assert_eq!(
        plan.countdown(after(78 * 60_000 + 1000)),
        "Keeping awake, 41:59 left"
    );
    assert_eq!(
        plan.countdown(after(120 * 60_000 - 1)),
        "Keeping awake, 0:01 left"
    );
}

#[test]
fn the_wording_of_each_mode() {
    let start = now(at(2026, 6, 15, 12, 0), &zulu);
    let plan = |mode| Plan::start(mode, start).expect("plan");
    assert_eq!(plan(Mode::Off).status(start), "Off");
    assert_eq!(plan(Mode::Off).tooltip(start), None);
    assert_eq!(plan(Mode::Indefinite).status(start), "Keeping awake");
    assert_eq!(
        plan(Mode::Indefinite).tooltip(start).as_deref(),
        Some("Keeping awake")
    );
    assert_eq!(
        plan(Mode::For { minutes: 30 }).tooltip(start).as_deref(),
        Some("Keeping awake until 12:30")
    );
    assert_eq!(
        plan(until(18, 0)).status(start),
        "Keeping awake until 18:00"
    );
    assert_eq!(
        plan(until(18, 0)).countdown(start),
        "Keeping awake until 18:00, 6:00:00 left"
    );
}

#[test]
fn an_unknown_time_zone_refuses_only_until() {
    let start = now(at(2026, 6, 15, 12, 0), &|_| None);
    assert_eq!(Plan::start(until(18, 0), start), None);
    assert!(Plan::start(Mode::Indefinite, start).is_some());
}
