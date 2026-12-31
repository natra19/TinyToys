//! A harmless process for tests of the process actions.
//!
//! `tt-fake-process [--seconds N] [--children K]` starts K copies of itself, prints
//! `READY <child PIDs>`, waits and exits by itself after at most N seconds (60). A scenario
//! that needs a unique name runs a renamed copy of the file; children use the same file.
//!
//! - `--hold PATH` keeps the file open until the process ends.
//! - `--window` shows a window that answers. With `--hang N` it first stops answering for N
//!   seconds. `--hidden-desktop-only` refuses to show it anywhere else.

use std::fs::File;
use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use tt_win::test_support::{FakeWindow, desktop_name};

const MAX_SECONDS: u64 = 60;
const MAX_CHILDREN: u64 = 8;

fn value(name: &str) -> Option<String> {
    std::env::args()
        .skip_while(|argument| argument != name)
        .nth(1)
}

fn argument(name: &str) -> Option<u64> {
    value(name)?.parse().ok()
}

fn given(name: &str) -> bool {
    std::env::args().any(|argument| argument == name)
}

fn window() -> std::io::Result<Option<FakeWindow>> {
    if !given("--window") {
        return Ok(None);
    }
    if given("--hidden-desktop-only") && !desktop_name()?.starts_with("tt-hidden-") {
        return Err(std::io::Error::other("not on a hidden desktop"));
    }
    Ok(Some(FakeWindow::open()?))
}

fn main() -> std::io::Result<()> {
    let seconds = argument("--seconds").map_or(MAX_SECONDS, |s| s.min(MAX_SECONDS));
    let children = argument("--children").map_or(0, |c| c.min(MAX_CHILDREN));
    let mut ready = String::from("READY");
    for _ in 0..children {
        let child = Command::new(std::env::current_exe()?)
            .args(["--seconds", &seconds.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        ready.push_str(&format!(" {}", child.id()));
    }
    let _held = value("--hold").map(File::open).transpose()?;
    let window = window()?;
    let mut out = std::io::stdout();
    // Nobody may be reading; the process still has to live its time.
    let _ = writeln!(out, "{ready}").and_then(|()| out.flush());
    let Some(window) = window else {
        thread::sleep(Duration::from_secs(seconds));
        return Ok(());
    };
    // the window's thread pumps or sleeps, so another one keeps the time limit
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(seconds));
        std::process::exit(0);
    });
    let hang = argument("--hang").map_or(0, |s| s.min(MAX_SECONDS));
    thread::sleep(Duration::from_secs(hang));
    window.pump();
    Ok(())
}
