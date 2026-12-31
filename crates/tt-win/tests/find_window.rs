//! "Not responding" and "Find window" against real windows, all on a hidden desktop: none is
//! ever seen and none can take the focus.

#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tt_core::perf::ProcessRecord;
use tt_win::process::Snapshot;
use tt_win::test_support::{ChildProcess, ProbeWindow, on_hidden_desktop};
use tt_win::window_at::{Picked, window_at};
use tt_win::window_style::Rect;

const FAKE: &str = env!("CARGO_BIN_EXE_tt-fake-process");

/// A fake with a window; it inherits the hidden desktop of this process.
fn fake(extra: &[&str]) -> ChildProcess {
    let mut command = Command::new(FAKE);
    command
        .args(["--window", "--hidden-desktop-only"])
        .args(extra)
        .stdout(Stdio::piped());
    let mut process = ChildProcess::spawn(&mut command).unwrap();
    let mut line = String::new();
    BufReader::new(process.stdout().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.starts_with("READY"), "the fake opened no window");
    process
}

fn record(snapshot: &mut Snapshot, pid: u32) -> ProcessRecord {
    let records = snapshot.take().unwrap();
    records.into_iter().find(|r| r.identity.pid == pid).unwrap()
}

/// Waits for Windows' own verdict, which takes about 5 s.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn a_window_that_stops_pumping_marks_its_process_until_it_answers_again() {
    if !on_hidden_desktop("a_window_that_stops_pumping_marks_its_process_until_it_answers_again") {
        return;
    }
    let answering = fake(&[]);
    let hung = fake(&["--hang", "12"]);
    let mut snapshot = Snapshot::default();
    let first = record(&mut snapshot, hung.pid());
    assert!(first.has_window && !first.not_responding);
    wait_until("the hung window was never reported", || {
        record(&mut snapshot, hung.pid()).not_responding
    });
    let other = record(&mut snapshot, answering.pid());
    assert!(other.has_window && !other.not_responding);
    wait_until("the mark never cleared", || {
        !record(&mut snapshot, hung.pid()).not_responding
    });
}

#[test]
fn the_window_at_a_point_gives_its_process() {
    if !on_hidden_desktop("the_window_at_a_point_gives_its_process") {
        return;
    }
    let other = fake(&[]);
    let inside_fake = window_at(200, 180);
    assert!(
        matches!(inside_fake, Picked::Window { pid, .. } if pid == other.pid()),
        "{inside_fake:?}"
    );
    let probe = ProbeWindow::open(Rect {
        x: 600,
        y: 100,
        width: 200,
        height: 200,
    })
    .unwrap();
    assert_eq!(
        window_at(700, 200),
        Picked::Window {
            window: probe.id(),
            pid: std::process::id()
        }
    );
}
