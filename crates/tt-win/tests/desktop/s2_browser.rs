//! S2 and S4 in a Chrome of our own with a temporary profile.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use tt_win::clipboard::{self, Item, READ_TIMEOUT};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::test_support::{ChildProcess, DesktopSession, chord, find_window, skip, window_title};

use crate::common::{A, C, V, clipboard_text, desktop, report, wait_until, write_hidden};

const PAGE: &str = "<!doctype html><meta charset=utf-8><title>ttpage|</title>\
<textarea id=t rows=10 cols=60 autofocus></textarea><script>\
var t=document.getElementById('t');\
t.addEventListener('input',function(){document.title='ttpage|'+t.value});\
t.addEventListener('keydown',function(e){if(e.key==='Delete'){t.select()}});\
t.focus()</script>";

fn chrome() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|root| Path::new(&root).join(r"Google\Chrome\Application\chrome.exe"))
        .find(|p| p.is_file())
}

struct Browser {
    target: Target,
    // Dropped in this order: the processes first, then their profile.
    _process: ChildProcess,
    _dir: tempfile::TempDir,
}

fn open() -> Result<Browser, String> {
    let exe = chrome().ok_or("Chrome is not installed")?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command
        .arg(format!(
            "--user-data-dir={}",
            dir.path().join("profile").display()
        ))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-sync",
        ])
        .arg("--disable-extensions")
        .arg(format!(
            "--app=file:///{}",
            page.display().to_string().replace('\\', "/")
        ));
    let process = ChildProcess::spawn(&mut command).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let target = loop {
        if let Some(target) = find_window(&process, "ttpage|") {
            break target;
        }
        if start.elapsed() > Duration::from_secs(30) {
            return Err("no window of our own Chrome appeared".into());
        }
        thread::sleep(Duration::from_millis(100));
    };
    thread::sleep(Duration::from_secs(3)); // loading must finish before the first key
    Ok(Browser {
        target,
        _process: process,
        _dir: dir,
    })
}

fn text(target: &Target) -> String {
    window_title(target.id())
        .split_once("ttpage|")
        .map_or(String::new(), |(_, rest)| {
            rest.trim_end_matches(" - Google Chrome").to_string()
        })
}

fn key(session: &DesktopSession, target: &Target, mods: Modifiers, vk: u16) {
    assert!(target.activate(), "our Chrome is not in front");
    chord(session, target, mods, vk).expect("send");
}

/// Empties the textarea: Delete selects all (see PAGE), a second one deletes.
fn empty(session: &DesktopSession, target: &Target) {
    key(session, target, Modifiers::NONE, 0x2E);
    key(session, target, Modifiers::NONE, 0x2E);
    assert!(
        wait_until(Duration::from_secs(3), || text(target).is_empty()),
        "not emptied"
    );
}

/// Old and lost pastes out of `rounds`, stopping at three failures.
fn paste_rounds(
    session: &DesktopSession,
    target: &Target,
    settle: Duration,
    delay: Duration,
    rounds: usize,
) -> (usize, usize, usize) {
    let (mut old, mut lost, mut done) = (0, 0, 0);
    while done < rounds && old + lost < 3 {
        empty(session, target);
        let result = format!("TT-MARK result {done}");
        done += 1;
        let snapshot = clipboard::snapshot(READ_TIMEOUT).expect("snapshot");
        let written = write_hidden(vec![Item::Text(result.clone())]);
        thread::sleep(settle);
        key(session, target, Modifiers::CTRL, V);
        thread::sleep(delay);
        clipboard::restore(&snapshot, Some(written), READ_TIMEOUT).expect("restore");
        if !wait_until(Duration::from_secs(2), || !text(target).is_empty()) {
            lost += 1;
        } else if text(target) != result {
            old += 1;
        }
    }
    (old, lost, done)
}

fn copy_rounds(session: &DesktopSession, target: &Target) {
    empty(session, target);
    write_hidden(vec![Item::Text("TT-MARK seed".into())]);
    key(session, target, Modifiers::CTRL, V);
    assert!(wait_until(Duration::from_secs(5), || text(target) == "TT-MARK seed"));
    // Without a selection: the caret is at the end.
    let before = clipboard::sequence_number();
    key(session, target, Modifiers::CTRL, C);
    let changed = wait_until(Duration::from_secs(1), || {
        clipboard::sequence_number() != before
    });
    report(&format!(
        "S4 Chrome, no selection: sequence changed = {changed}"
    ));
    key(session, target, Modifiers::CTRL, A);
    let start = Instant::now();
    key(session, target, Modifiers::CTRL, C);
    let changed = wait_until(Duration::from_secs(1), || {
        clipboard::sequence_number() != before
    });
    let took = start.elapsed().as_millis();
    let matches = changed && clipboard_text().as_deref() == Some("TT-MARK seed");
    report(&format!(
        "S4 Chrome, selection: changed = {changed} in {took} ms, text ok = {matches}"
    ));
    assert!(matches);
}

#[test]
#[ignore = "uses the real desktop"]
fn s2_s4_chrome() {
    let Some(desktop) = desktop() else { return };
    write_hidden(vec![Item::Text("TT-MARK original".into())]);
    let browser = match open() {
        Ok(browser) => browser,
        Err(reason) => return skip(&format!("S2/S4 Chrome: {reason}")),
    };
    let (session, target) = (&desktop.session, &browser.target);
    // Chrome's own copy adds to the user's clipboard history.
    if std::env::var_os("TT_NATIVE_COPY").is_some() {
        copy_rounds(session, target);
    }
    write_hidden(vec![Item::Text("TT-MARK original".into())]);
    let mut failed_at_default = 0;
    for (settle, delay) in [(0, 500), (50, 500), (50, 0), (50, 20), (50, 80)] {
        let (old, lost, done) = paste_rounds(
            session,
            target,
            Duration::from_millis(settle),
            Duration::from_millis(delay),
            50,
        );
        report(&format!(
            "S2 Chrome: settle {settle} ms, restore delay {delay} ms: {old} old, {lost} lost in {done}"
        ));
        if (settle, delay) == (50, 500) {
            failed_at_default += old + lost + (50 - done);
        }
    }
    assert_eq!(failed_at_default, 0);
}
