//! Cases raised in review: races, a killed target, dialogs, full screen.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use tt_win::pins::{PinEvent, UnpinReason, probe};
use tt_win::test_support::ChildProcess;
use tt_win::window_style::{Point, monitor_at, set_topmost};

use crate::support::{STYLE, Window, desktop, rect, start, wait_until};

const ENV: &str = "TT_TEST_PAIR";
const READY: &str = "TT-PAIR ";

/// The helper process with a window and a dialog it owns.
#[test]
#[ignore = "entry point of a helper process"]
fn pair_process() {
    if std::env::var_os(ENV).is_some() {
        probe::serve_owned_pair(|owner, dialog| {
            let mut out = std::io::stdout();
            let _ = writeln!(out, "{READY}{owner} {dialog}");
            let _ = out.flush();
        })
        .expect("windows");
    }
}

fn open_pair() -> (ChildProcess, isize, isize) {
    let mut command = Command::new(std::env::current_exe().expect("exe"));
    command
        .args([
            "review::pair_process",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(ENV, "1")
        .stdout(Stdio::piped());
    let mut process = ChildProcess::spawn(&mut command).expect("helper");
    let output = BufReader::new(process.stdout().expect("output"));
    let ids = output
        .lines()
        .map_while(Result::ok)
        .find_map(|l| l.split_once(READY).map(|(_, ids)| ids.to_owned()))
        .expect("the helper did not start");
    let mut ids = ids.split_whitespace().map(|v| v.parse().expect("handle"));
    let (owner, dialog) = (ids.next().expect("owner"), ids.next().expect("dialog"));
    (process, owner, dialog)
}

#[test]
#[ignore = "uses the real desktop"]
fn a_window_that_is_not_there_to_see_is_not_reported_as_pinned() {
    let Some(_session) = desktop() else { return };
    let window = Window::at(200, 200, 400, 300);
    probe::hide(window.id);
    assert!(wait_until(|| !probe::visible(window.id)));
    let pins = start(STYLE);
    pins.pins.pin(window.id);
    assert_eq!(pins.next(), PinEvent::PinFailed { window: window.id });
    assert!(wait_until(|| !probe::topmost(window.id)) && !probe::marked(window.id));
    assert!(probe::borders().is_empty());
    assert_eq!(probe::hook_count(), 0);
}

#[test]
#[ignore = "uses the real desktop"]
fn a_border_is_placed_although_the_window_above_is_gone() {
    let Some(_session) = desktop() else { return };
    let area = rect(300, 300, 200, 100);
    assert_eq!(probe::place_after_gone_window(area), (true, area));
}

#[test]
#[ignore = "uses the real desktop"]
fn a_close_request_leaves_the_border() {
    let Some(_session) = desktop() else { return };
    let window = Window::at(200, 200, 400, 300);
    let pins = start(STYLE);
    pins.pin(window.id);
    let border = pins.border();
    probe::close_sent(border);
    assert!(probe::exists(border));
}

#[test]
#[ignore = "uses the real desktop"]
fn a_killed_process_takes_its_pin_and_border_along() {
    let Some(_session) = desktop() else { return };
    let (killed, owner, _) = open_pair();
    // Another window in front: the killed one is in the background.
    let front = Window::at(700, 200, 400, 300);
    let pins = start(STYLE);
    pins.pin(owner);
    assert!(front.test.focus());
    drop(killed);
    assert_eq!(
        pins.next(),
        PinEvent::Unpinned {
            window: owner,
            reason: UnpinReason::Gone
        }
    );
    assert!(probe::borders().is_empty());
    assert_eq!(probe::hook_count(), 0);
}

#[test]
#[ignore = "uses the real desktop"]
fn an_owned_dialog_follows_its_pinned_owner() {
    let Some(_session) = desktop() else { return };
    let (_process, owner, dialog) = open_pair();
    assert_eq!(probe::describe(dialog).expect("dialog").owners, [owner]);
    let pins = start(STYLE);
    pins.pin(owner);
    let border = pins.border();
    assert!(wait_until(|| probe::topmost(dialog)
        && probe::is_above(dialog, owner)
        && probe::is_above(border, owner)));
    pins.pins.unpin(owner);
    pins.next();
    assert!(wait_until(
        || !probe::topmost(dialog) && !probe::topmost(owner)
    ));

    // A dialog that was on top by itself stays so.
    set_topmost(dialog, true).expect("topmost");
    pins.pin(owner);
    pins.pins.unpin(owner);
    pins.next();
    assert!(wait_until(
        || probe::topmost(dialog) && !probe::topmost(owner)
    ));
}

#[test]
#[ignore = "uses the real desktop"]
fn no_border_over_full_screen_and_the_maximised_one_fills_the_work_area() {
    let Some(_session) = desktop() else { return };
    let window = Window::at(200, 200, 500, 350);
    assert!(window.test.focus());
    let pins = start(STYLE);
    pins.pin(window.id);
    let border = pins.border();
    let inside = Point { x: 300, y: 300 };
    let work = monitor_at(inside).expect("monitor").work;
    probe::maximise(window.id);
    assert!(wait_until(
        || probe::visible(border) && probe::rect(border) == work
    ));
    probe::restore(window.id);
    assert!(wait_until(|| probe::rect(border) != work));
    probe::full_screen(window.id);
    assert!(wait_until(|| !probe::visible(border)));
    assert!(probe::topmost(window.id), "still pinned");
}
