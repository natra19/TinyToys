use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::thread;
use std::time::Duration;

use tt_win::clipboard::{self, Item, READ_TIMEOUT, Restored, Retention};
use tt_win::input::{Modifiers, PASTE_SETTLE};
use tt_win::test_support::{DesktopSession, EditKind, TestWindow, WindowOptions, chord};

use crate::common::{Desktop, V, desktop, report, wait_until, write_hidden};

const ORIGINAL: &str = "TT-MARK original";
const SETTLE_MS: u64 = PASTE_SETTLE.as_millis() as u64;

#[derive(Clone, Copy)]
struct Timing {
    /// Pause between writing the result and Ctrl+V.
    settle: Duration,
    /// Pause between Ctrl+V and the restore.
    restore: Duration,
}

impl Timing {
    fn new(settle: u64, restore: u64) -> Self {
        Self {
            settle: Duration::from_millis(settle),
            restore: Duration::from_millis(restore),
        }
    }
}

#[derive(Debug, Default)]
struct Tally {
    rounds: usize,
    /// The target got the content from before the paste.
    old: usize,
    /// The target got nothing at all.
    lost: usize,
    /// The target got something else.
    other: usize,
}

/// One full paste sequence against the test window.
fn paste_once(session: &DesktopSession, window: &TestWindow, timing: Timing, tally: &mut Tally) {
    let result = format!("TT-MARK result {} Tiếng Việt", tally.rounds);
    tally.rounds += 1;
    window.set_text("");
    assert!(window.focus(), "test window not in front");
    let target = window.target().expect("target");
    let snapshot = clipboard::snapshot(READ_TIMEOUT).expect("snapshot");
    let written = clipboard::write(
        vec![Item::Text(result.clone())],
        Retention::Temporary,
        &snapshot.privacy,
        Some(snapshot.sequence),
        READ_TIMEOUT,
    )
    .expect("write");
    thread::sleep(timing.settle);
    chord(session, &target, Modifiers::CTRL, V).expect("send");
    thread::sleep(timing.restore);
    let restored = clipboard::restore(&snapshot, Some(written), READ_TIMEOUT).expect("restore");
    assert!(
        matches!(restored, Restored::Done(_)),
        "someone else wrote the clipboard"
    );
    if !wait_until(Duration::from_secs(2), || !window.text().is_empty()) {
        tally.lost += 1;
        return;
    }
    let text = window.text();
    if text == ORIGINAL {
        tally.old += 1;
    } else if text != result {
        tally.other += 1;
        report(&format!(
            "S2 unexpected text: {} chars instead of {}, starts with the result: {}",
            text.chars().count(),
            result.chars().count(),
            text.starts_with(&result)
        ));
    }
}

impl Tally {
    fn failures(&self) -> usize {
        self.old + self.lost + self.other
    }
}

/// Up to `rounds` pastes, stopping once the delay is clearly too short.
fn run(session: &DesktopSession, window: &TestWindow, timing: Timing, rounds: usize) -> Tally {
    let mut tally = Tally::default();
    while tally.rounds < rounds && tally.old < 3 {
        paste_once(session, window, timing, &mut tally);
    }
    tally
}

fn line(label: &str, timing: Timing, tally: &Tally) {
    report(&format!(
        "S2 {label}: settle {} ms, restore delay {} ms: {} old, {} lost, {} other in {}",
        timing.settle.as_millis(),
        timing.restore.as_millis(),
        tally.old,
        tally.lost,
        tally.other,
        tally.rounds
    ));
}

fn smallest_delay(desktop: &Desktop, window: &TestWindow, label: &str) {
    for ms in [0, 5, 10, 20, 40, 80, 160] {
        let timing = Timing::new(SETTLE_MS, ms);
        let tally = run(&desktop.session, window, timing, 50);
        line(label, timing, &tally);
        if tally.failures() == 0 {
            return;
        }
    }
}

const KINDS: [(&str, EditKind); 2] = [("Edit", EditKind::Edit), ("RichEdit", EditKind::RichEdit)];

/// The acceptance run: the settle and restore delays the app uses.
#[test]
#[ignore = "uses the real desktop"]
fn s2_paste_and_restore() {
    let Some(desktop) = desktop() else { return };
    write_hidden(vec![Item::Text(ORIGINAL.into())]);
    for (label, kind) in KINDS {
        let window = TestWindow::open(kind, WindowOptions::default()).expect("test window");
        let timing = Timing::new(SETTLE_MS, 500);
        let tally = run(&desktop.session, &window, timing, 50);
        line(label, timing, &tally);
        assert_eq!(tally.failures(), 0, "{label}: {tally:?}");
    }
}

/// Measurements only: shorter settle and restore delays are expected to fail.
#[test]
#[ignore = "takes several minutes on the real desktop"]
fn s2_measure_delays() {
    let Some(desktop) = desktop() else { return };
    write_hidden(vec![Item::Text(ORIGINAL.into())]);
    for (label, kind) in KINDS {
        let window = TestWindow::open(kind, WindowOptions::default()).expect("test window");
        for settle in [0, 10, 20] {
            let timing = Timing::new(settle, 500);
            let tally = run(&desktop.session, &window, timing, 100);
            line(label, timing, &tally);
        }
        smallest_delay(&desktop, &window, label);
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn s2_under_load_and_slow_target() {
    let Some(desktop) = desktop() else { return };
    write_hidden(vec![Item::Text(ORIGINAL.into())]);
    let stop = Arc::new(AtomicBool::new(false));
    let cores = thread::available_parallelism().map_or(4, usize::from);
    let load: Vec<_> = (0..cores * 2)
        .map(|_| {
            let stop = stop.clone();
            thread::spawn(move || while !stop.load(SeqCst) {})
        })
        .collect();
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let timing = Timing::new(SETTLE_MS, 500);
    let loaded = run(&desktop.session, &window, timing, 50);
    line("Edit under CPU load", timing, &loaded);
    smallest_delay(&desktop, &window, "Edit under CPU load");
    stop.store(true, SeqCst);
    load.into_iter().for_each(|t| drop(t.join()));
    drop(window);
    assert_eq!(loaded.failures(), 0, "under load: {loaded:?}");

    for (slow, delay, expected_old) in [(300, 500, false), (800, 500, true), (800, 1500, false)] {
        let options = WindowOptions {
            slow_paste: Duration::from_millis(slow),
            ..WindowOptions::default()
        };
        let window = TestWindow::open(EditKind::Edit, options).expect("slow window");
        let timing = Timing::new(SETTLE_MS, delay);
        let tally = run(&desktop.session, &window, timing, 5);
        line(&format!("target slow by {slow} ms"), timing, &tally);
        assert_eq!(tally.old > 0, expected_old, "slow {slow} delay {delay}");
        assert_eq!(tally.lost + tally.other, 0, "slow {slow} delay {delay}");
    }
}
