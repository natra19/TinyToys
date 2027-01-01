use std::time::{Duration, Instant};

use super::*;

const OFF: Membership = member(false, false);
const PENDING: Membership = member(true, false);
const BOTH: Membership = member(true, true);
const TOKEN_ONLY: Membership = member(false, true);
const ADD: AccessChange = AccessChange::Add;
const REMOVE: AccessChange = AccessChange::Remove;

const fn member(in_group: bool, in_token: bool) -> Membership {
    Membership {
        in_group,
        in_token,
        supported: true,
    }
}

const fn unsupported(in_group: bool, in_token: bool) -> Membership {
    Membership {
        supported: false,
        ..member(in_group, in_token)
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn every_row_of_the_access_table() {
    use FpsAccess as A;
    use FpsStep as S;
    let rows = [
        (OFF, false, S::Nothing, A::Off),
        (OFF, false, S::Changing(ADD), A::Waiting),
        (OFF, false, S::Cancelled(ADD), A::Refused),
        (PENDING, true, S::Changed(ADD), A::SignOutNeeded),
        (PENDING, true, S::Nothing, A::SignOutNeeded),
        (BOTH, true, S::Changed(ADD), A::Active),
        (BOTH, true, S::Nothing, A::Active),
        (OFF, false, S::Failed(ADD), A::Blocked),
        (BOTH, true, S::CaptureDenied, A::Blocked),
        (BOTH, false, S::Nothing, A::AlreadyHad),
        (TOKEN_ONLY, false, S::Nothing, A::AlreadyHad),
        (BOTH, true, S::Changing(REMOVE), A::Removing),
        (TOKEN_ONLY, true, S::Changed(REMOVE), A::RemovedUntilSignOut),
        (TOKEN_ONLY, true, S::Nothing, A::RemovedUntilSignOut),
        (OFF, true, S::Changed(REMOVE), A::Off),
    ];
    for (membership, added, step, expected) in rows {
        let found = FpsAccess::derive(membership, added, step);
        assert_eq!(found, expected, "{membership:?} {added} {step:?}");
    }
}

#[test]
fn a_refused_or_failed_removal_is_refused_and_never_blocked() {
    for step in [FpsStep::Cancelled(REMOVE), FpsStep::Failed(REMOVE)] {
        for membership in [BOTH, PENDING] {
            let state = FpsAccess::derive(membership, true, step);
            assert_eq!(state, FpsAccess::Refused, "{membership:?} {step:?}");
        }
    }
}

#[test]
fn a_denied_capture_is_blocked_also_for_access_the_app_added() {
    // The page offers Remove access here because the flag is true.
    let state = FpsAccess::derive(BOTH, true, FpsStep::CaptureDenied);
    assert_eq!(state, FpsAccess::Blocked);
    let removing = FpsAccess::derive(BOTH, true, FpsStep::Changing(REMOVE));
    assert_eq!(removing, FpsAccess::Removing);
}

#[test]
fn sign_out_is_needed_also_for_access_the_app_did_not_add() {
    let state = FpsAccess::derive(PENDING, false, FpsStep::Nothing);
    assert_eq!(state, FpsAccess::SignOutNeeded);
}

#[test]
fn an_unsupported_account_shows_so_instead_of_off() {
    use FpsAccess as A;
    for step in [
        FpsStep::Nothing,
        FpsStep::Failed(ADD),
        FpsStep::Cancelled(ADD),
    ] {
        let state = FpsAccess::derive(unsupported(false, false), false, step);
        assert_eq!(state, A::Unsupported, "{step:?}");
    }
    // Access from elsewhere is still told as it is.
    for (membership, expected) in [
        (unsupported(true, false), A::SignOutNeeded),
        (unsupported(true, true), A::AlreadyHad),
        (unsupported(false, true), A::AlreadyHad),
    ] {
        let state = FpsAccess::derive(membership, false, FpsStep::Nothing);
        assert_eq!(state, expected, "{membership:?}");
    }
}

#[test]
fn a_step_that_windows_has_overtaken_is_forgotten() {
    let failed_add = FpsAccess::derive(BOTH, false, FpsStep::Failed(ADD));
    assert_eq!(failed_add, FpsAccess::AlreadyHad);
    let cancelled_remove = FpsAccess::derive(OFF, true, FpsStep::Cancelled(REMOVE));
    assert_eq!(cancelled_remove, FpsAccess::Off);
    let denied_without_token = FpsAccess::derive(PENDING, true, FpsStep::CaptureDenied);
    assert_eq!(denied_without_token, FpsAccess::SignOutNeeded);
}

#[test]
fn the_flag_is_set_before_an_add_only_when_the_account_is_not_in_the_group() {
    assert!(added_by_app_before_add(OFF, false));
    assert!(added_by_app_before_add(TOKEN_ONLY, false));
    assert!(!added_by_app_before_add(PENDING, false));
    assert!(!added_by_app_before_add(BOTH, false));
    assert!(added_by_app_before_add(BOTH, true));
    assert!(!added_by_app_before_add(unsupported(false, false), false));
}

#[test]
fn a_read_keeps_the_flag_until_neither_group_nor_token_has_the_account() {
    for membership in [PENDING, BOTH, TOKEN_ONLY] {
        assert!(added_by_app_after_read(membership, true), "{membership:?}");
        assert!(
            !added_by_app_after_read(membership, false),
            "{membership:?}"
        );
    }
    assert!(!added_by_app_after_read(OFF, true));
}

/// `count` frames of `frame_ms`, `step` apart, the first at `from`.
fn feed(stats: &mut FrameStats, from: Instant, count: u32, step: Duration, frame_ms: f64) {
    for i in 0..count {
        stats.push(frame_ms, from + step * i);
    }
}

#[test]
fn fps_and_frame_time_cover_the_last_second() {
    let start = Instant::now();
    let mut stats = FrameStats::default();
    feed(&mut stats, start, 10, ms(100), 40.0);
    feed(&mut stats, start + ms(1000), 49, ms(20), 20.0);
    stats.push(45.0, start + ms(1980));
    let reading = stats.reading(start + ms(1990));
    assert_eq!(reading.fps, Some(50.0));
    assert_eq!(reading.frame_ms, Some(20.5));
    assert_eq!(reading.max_frame_ms, Some(45.0));
}

#[test]
fn the_one_percent_low_needs_100_frames() {
    let start = Instant::now();
    let mut stats = FrameStats::default();
    feed(&mut stats, start, 97, ms(5), 10.0);
    stats.push(20.0, start + ms(485));
    stats.push(40.0, start + ms(490));
    assert_eq!(stats.reading(start + ms(500)).low1, None, "99 frames");
    stats.push(10.0, start + ms(495));
    assert_eq!(stats.reading(start + ms(500)).low1, Some(50.0));
}

#[test]
fn frames_older_than_30_seconds_are_forgotten() {
    let start = Instant::now();
    let mut stats = FrameStats::default();
    feed(&mut stats, start, 100, ms(1), 50.0);
    feed(&mut stats, start + ms(20_000), 100, ms(1), 10.0);
    assert_eq!(stats.reading(start + ms(20_100)).low1, Some(20.0));
    stats.push(10.0, start + ms(30_200));
    assert_eq!(stats.reading(start + ms(30_200)).low1, Some(100.0));
}

#[test]
fn no_frames_for_2_seconds_is_no_reading() {
    let start = Instant::now();
    let mut stats = FrameStats::default();
    feed(&mut stats, start, 100, ms(1), 10.0);
    let paused = stats.reading(start + ms(1500));
    assert_eq!((paused.fps, paused.frame_ms), (None, None));
    assert_eq!(paused.low1, Some(100.0));
    assert_eq!(stats.reading(start + ms(2100)), FpsReading::default());
}

#[test]
fn values_that_are_no_durations_are_ignored() {
    let start = Instant::now();
    let mut stats = FrameStats::default();
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        stats.push(bad, start);
    }
    assert_eq!(stats.reading(start), FpsReading::default());
    stats.push(10.0, start);
    stats.clear();
    assert_eq!(stats.reading(start), FpsReading::default());
}

#[test]
fn the_target_switches_after_2_seconds_in_front() {
    let start = Instant::now();
    let mut rule = TargetRule::default();
    rule.foreground(10, "game.exe", start);
    assert_eq!(rule.switches_at(), Some(start + ms(2000)));
    assert_eq!(rule.target(start + ms(1999)), None);
    assert_eq!(rule.target(start + ms(2000)), Some(10));
    assert_eq!(rule.switches_at(), None);

    rule.foreground(20, "other.exe", start + ms(3000));
    rule.foreground(10, "game.exe", start + ms(4000));
    assert_eq!(rule.target(start + ms(9000)), Some(10), "a short visit");

    rule.foreground(20, "other.exe", start + ms(10_000));
    rule.foreground(20, "other.exe", start + ms(11_000));
    assert_eq!(rule.target(start + ms(12_000)), Some(20));
}

#[test]
fn ignored_processes_leave_the_target_alone() {
    let start = Instant::now();
    let mut rule = TargetRule::default();
    rule.foreground(10, "game.exe", start);
    for (i, name) in ["TinyToys.exe", "explorer.exe", "DWM.EXE"]
        .iter()
        .enumerate()
    {
        let at = start + ms(3000 * (i as u64 + 1));
        rule.foreground(99, name, at);
        assert_eq!(rule.switches_at(), None, "{name}");
        assert_eq!(rule.target(at + ms(2500)), Some(10), "{name}");
    }
    rule.foreground(0, "", start + ms(20_000));
    assert_eq!(rule.switches_at(), None);
}

#[test]
fn a_target_without_frames_for_2_seconds_is_no_game() {
    let start = Instant::now();
    let mut rule = TargetRule::default();
    rule.foreground(10, "game.exe", start);
    assert!(!rule.has_game(start + ms(2000)));
    rule.frame(start + ms(2100));
    assert!(rule.has_game(start + ms(4099)));
    assert!(!rule.has_game(start + ms(4100)));

    rule.frame(start + ms(5000));
    rule.foreground(20, "other.exe", start + ms(5000));
    assert!(
        !rule.has_game(start + ms(7000)),
        "another target, no frame yet"
    );
}

#[test]
fn capture_depends_on_the_token_and_not_on_what_the_page_says() {
    for step in [
        FpsStep::Nothing,
        FpsStep::Changing(REMOVE),
        FpsStep::Cancelled(REMOVE),
        FpsStep::Failed(REMOVE),
        FpsStep::Changed(REMOVE),
    ] {
        for ours in [false, true] {
            assert!(may_capture(BOTH, ours, step), "{step:?}");
            assert!(!may_capture(PENDING, ours, step), "{step:?}");
            assert!(!may_capture(OFF, ours, step), "{step:?}");
        }
        // through another group it goes on; after our own removal it ends at once
        assert!(may_capture(TOKEN_ONLY, false, step), "{step:?}");
        assert!(!may_capture(TOKEN_ONLY, true, step), "{step:?}");
    }
    assert!(!may_capture(BOTH, true, FpsStep::CaptureDenied));
}

#[test]
fn taking_the_front_process_forgets_the_earlier_target() {
    let start = Instant::now();
    let mut rule = TargetRule::default();
    rule.take(10, "game.exe", start);
    assert_eq!(rule.target(start), Some(10));
    rule.take(99, "explorer.exe", start + ms(1));
    assert_eq!(
        (rule.target(start + ms(5000)), rule.switches_at()),
        (None, None)
    );
}
