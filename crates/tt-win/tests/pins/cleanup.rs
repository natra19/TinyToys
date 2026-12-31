//! Stop, leftovers of a killed process, and a target that does not respond.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use tt_win::pins::{PinEvent, probe};
use tt_win::test_support::{ChildProcess, WindowOptions};

use crate::support::{STYLE, Window, desktop, rect, start, wait_until};

const ENV: &str = "TT_TEST_PINNER";
const PINNED: &str = "TT-PINNED";
/// Stop and pin must come back well before the hung window wakes up.
const HANG: Duration = Duration::from_secs(12);
const PROMPT: Duration = Duration::from_secs(3);

/// The helper process that pins a window and waits to be killed.
#[test]
#[ignore = "entry point of the process that is killed"]
fn pinner_process() {
    let Some(window) = std::env::var(ENV).ok().and_then(|v| v.parse().ok()) else {
        return;
    };
    let pins = start(STYLE);
    pins.pin(window);
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{PINNED}");
    let _ = out.flush();
    thread::sleep(Duration::from_secs(60));
}

fn kill_a_pinner_of(window: isize) {
    let mut command = Command::new(std::env::current_exe().expect("exe"));
    command
        .args([
            "cleanup::pinner_process",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(ENV, window.to_string())
        .stdout(Stdio::piped());
    let mut pinner = ChildProcess::spawn(&mut command).expect("pinner");
    let output = BufReader::new(pinner.stdout().expect("output"));
    assert!(
        output
            .lines()
            .map_while(Result::ok)
            .any(|l| l.contains(PINNED)),
        "the pinner did not pin"
    );
    // Dropping it kills it, with no chance to clean up.
}

#[test]
#[ignore = "uses the real desktop"]
fn unpins_what_a_killed_process_left_behind() {
    let Some(_session) = desktop() else { return };
    let window = Window::at(200, 200, 400, 300);
    kill_a_pinner_of(window.id);
    assert!(probe::topmost(window.id) && probe::marked(window.id));

    let own = Window::at(650, 200, 400, 300);
    let pins = start(STYLE);
    pins.pin(own.id);
    pins.pins.unpin_leftovers();
    assert_eq!(pins.next(), PinEvent::LeftoversUnpinned { count: 1 });
    assert!(!probe::topmost(window.id) && !probe::marked(window.id));
    assert!(probe::topmost(own.id), "our own pin stays");
}

#[test]
#[ignore = "uses the real desktop"]
fn stop_and_drop_remove_everything() {
    let Some(_session) = desktop() else { return };
    let first = Window::at(200, 200, 400, 300);
    let second = Window::at(650, 200, 400, 300);
    for by_drop in [false, true] {
        let pins = start(STYLE);
        pins.pin(first.id);
        pins.pin(second.id);
        assert_eq!(probe::borders().len(), 2);
        if by_drop {
            drop(pins.pins);
        } else {
            pins.pins.stop();
        }
        for id in [first.id, second.id] {
            assert!(wait_until(|| !probe::topmost(id)) && !probe::marked(id));
        }
        assert!(probe::borders().is_empty());
        assert_eq!(probe::hook_count(), 0);
    }
}

fn hung_window() -> Window {
    let options = WindowOptions {
        slow_paste: HANG,
        ..WindowOptions::default()
    };
    Window::open(options, rect(200, 200, 400, 300))
}

#[test]
#[ignore = "uses the real desktop"]
fn a_hung_window_blocks_neither_the_caller_nor_stop() {
    let Some(_session) = desktop() else { return };
    let pinned = hung_window();
    let unpinned = hung_window();
    let pins = start(STYLE);
    pins.pin(pinned.id);
    probe::hang(probe::child(pinned.id));
    probe::hang(probe::child(unpinned.id));
    thread::sleep(Duration::from_millis(200));

    let started = Instant::now();
    pins.pins.pin(unpinned.id);
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "pin blocked"
    );
    assert_eq!(
        pins.next(),
        PinEvent::PinFailed {
            window: unpinned.id
        }
    );
    pins.pins.stop();
    assert!(
        started.elapsed() < PROMPT,
        "stop blocked: {:?}",
        started.elapsed()
    );
    assert!(!probe::marked(pinned.id) && !probe::marked(unpinned.id));
    assert!(probe::borders().is_empty());
    assert!(probe::topmost(pinned.id), "still hung, so not applied yet");
    // Once they respond again the requests take effect, in order.
    thread::sleep(HANG.saturating_sub(started.elapsed()));
    assert!(wait_until(
        || !probe::topmost(pinned.id) && !probe::topmost(unpinned.id)
    ));
}
