use super::*;

fn held(text: &str) -> Modifiers {
    let has = |name| text.split('+').any(|part| part == name);
    Modifiers {
        ctrl: has("Ctrl"),
        alt: has("Alt"),
        shift: has("Shift"),
        win: has("Win"),
    }
}

#[test]
fn exactly_the_capture_keys_of_windows_are_taken() {
    let fire = Verdict::Fire;
    let cases = [
        (SNAPSHOT, "", fire(CaptureKey::Capture)),
        (SNAPSHOT, "Alt", fire(CaptureKey::Window)),
        (S, "Win+Shift", fire(CaptureKey::Capture)),
        (R, "Win+Shift", fire(CaptureKey::Record)),
        (SNAPSHOT, "Win", Verdict::Pass),
        (SNAPSHOT, "Ctrl", Verdict::Pass),
        (SNAPSHOT, "Shift", Verdict::Pass),
        (SNAPSHOT, "Alt+Shift", Verdict::Pass),
        (SNAPSHOT, "Ctrl+Alt", Verdict::Pass),
        (SNAPSHOT, "Win+Alt", Verdict::Pass),
        (S, "", Verdict::Pass),
        (S, "Win", Verdict::Pass),
        (S, "Shift", Verdict::Pass),
        (S, "Ctrl+Win+Shift", Verdict::Pass),
        (S, "Win+Alt+Shift", Verdict::Pass),
        (R, "Win", Verdict::Pass),
        (R, "Win+Alt", Verdict::Pass),
        (u16::from(b'E'), "Win+Shift", Verdict::Pass),
    ];
    for (key, modifiers, expected) in cases {
        let mut keys = Keys::default();
        let found = keys.decide(key, true, 100, held(modifiers));
        assert_eq!(found, expected, "key {key:#x} with {modifiers:?}");
        let release = keys.decide(key, false, 180, held(modifiers));
        let taken = expected != Verdict::Pass;
        let wanted = if taken {
            Verdict::Swallow
        } else {
            Verdict::Pass
        };
        assert_eq!(release, wanted, "release of {key:#x} with {modifiers:?}");
    }
}

/// One event of a script: key, down, time, modifiers, verdict.
type Event = (u16, bool, u32, &'static str, Verdict);

fn run(script: &[Event]) {
    let mut keys = Keys::default();
    for (at, (key, down, time, modifiers, expected)) in script.iter().enumerate() {
        let found = keys.decide(*key, *down, *time, held(modifiers));
        assert_eq!(found, *expected, "event {at}");
    }
}

#[test]
fn a_held_key_fires_once_and_its_release_is_taken() {
    let fire = Verdict::Fire(CaptureKey::Capture);
    run(&[
        (S, true, 0, "Win+Shift", fire),
        (S, true, 500, "Win+Shift", Verdict::Swallow),
        (S, true, 533, "Win+Shift", Verdict::Swallow),
        // the modifiers were let go first: the key is still ours
        (S, true, 566, "", Verdict::Swallow),
        (S, false, 600, "", Verdict::Swallow),
        (S, true, 700, "Win+Shift", fire),
    ]);
}

#[test]
fn a_key_that_was_passed_is_not_taken_while_it_stays_down() {
    run(&[
        (S, true, 0, "", Verdict::Pass),
        (S, true, 500, "Win+Shift", Verdict::Pass),
        (S, false, 600, "Win+Shift", Verdict::Pass),
    ]);
}

#[test]
fn a_release_nobody_saw_does_not_cost_the_next_press() {
    let fire = Verdict::Fire(CaptureKey::Capture);
    run(&[
        (SNAPSHOT, true, 0, "", fire),
        (SNAPSHOT, true, 60_000, "", fire),
        (R, true, 70_000, "", Verdict::Pass),
        (
            R,
            true,
            80_000,
            "Win+Shift",
            Verdict::Fire(CaptureKey::Record),
        ),
    ]);
}

#[test]
fn keys_do_not_mix_and_the_clock_may_wrap() {
    let fire = Verdict::Fire(CaptureKey::Capture);
    run(&[
        (S, true, u32::MAX - 10, "Win+Shift", fire),
        (
            R,
            true,
            u32::MAX - 5,
            "Win+Shift",
            Verdict::Fire(CaptureKey::Record),
        ),
        (S, true, 20, "Win+Shift", Verdict::Swallow),
        (S, false, 30, "Win+Shift", Verdict::Swallow),
        (R, false, 40, "Win+Shift", Verdict::Swallow),
        // a release without a press passes
        (R, false, 50, "", Verdict::Pass),
    ]);
}
