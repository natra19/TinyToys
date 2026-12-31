//! The Performance window, the fake processes and the checks before anything is ended.
//! A scenario ends only processes it started itself, and only after the PID and creation time
//! the app shows match its own. Failure messages never carry rows of other processes.

use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use e2e::{
    App, Desk, TIMEOUT, Window, built_exe, open_tool_from_tray, wait_for, wait_until, windows_of,
};
use tempfile::TempDir;
use tt_win::input::Modifiers;
use tt_win::process::{ProcessIdentity, Snapshot};
use tt_win::test_support::ChildProcess;

use crate::common::{CHORD, SETTINGS, VK_ENTER, f_key};
use crate::converter_support::retype;

const TITLE: &str = "Performance";
/// The test hotkey of the tool.
pub const OPEN: u16 = f_key(11);
pub const VK_DELETE: u16 = 0x2E;
pub const KEY_P: u16 = 0x50;
pub const KEY_W: u16 = 0x57;
/// 100 ns ticks between 1601-01-01 and the Unix epoch.
const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// [`SETTINGS`] with the test hotkey of Performance.
pub fn settings() -> String {
    SETTINGS.replace(
        "[performance]\nopen_hotkey = \"\"",
        "[performance]\nopen_hotkey = \"Ctrl+Alt+Shift+F11\"",
    )
}

pub fn perf_window(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|window| window.title() == TITLE)
}

#[track_caller]
pub fn wait_open(app: &App) -> Window {
    wait_for("Performance with the keyboard", || {
        perf_window(app).filter(|window| window.target().is_foreground())
    })
}

#[track_caller]
pub fn wait_closed(app: &App) {
    wait_until("Performance to close", || perf_window(app).is_none());
}

/// Opens it by way of the tray; `None` after a skip.
#[track_caller]
pub fn open_from_tray(desk: &Desk, app: &App) -> Option<Window> {
    if !open_tool_from_tray(desk, app.pid(), "performance", "open-performance") {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return None;
    }
    Some(wait_open(app))
}

/// Unique copies of `tt-fake-process`, in a folder removed at the end.
pub struct Fakes {
    folder: TempDir,
    /// Begins the name of every copy of this scenario; no other process has it.
    pub prefix: String,
}

/// One fake with its children. Dropping it kills exactly these.
pub struct Fake {
    pub name: String,
    pub identity: ProcessIdentity,
    pub children: Vec<ProcessIdentity>,
    started: Instant,
    _process: ChildProcess,
}

impl Fake {
    /// A fake ends by itself after 60 s, which must not pass for having been ended.
    #[track_caller]
    pub fn assert_young(&self) {
        assert!(
            self.started.elapsed() < Duration::from_secs(55),
            "too slow: the fake process may have ended by itself"
        );
    }
}

impl Fakes {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        Self {
            folder: tempfile::tempdir().expect("temporary folder"),
            prefix: format!("ttpm{}x{number}", std::process::id()),
        }
    }

    #[track_caller]
    pub fn start(&self, suffix: &str, children: usize) -> Fake {
        self.start_with(suffix, children, &[])
    }

    /// [`Self::start`] with more switches of the fake, such as `--window`.
    #[track_caller]
    pub fn start_with(&self, suffix: &str, children: usize, extra: &[&OsStr]) -> Fake {
        let name = format!("{}{suffix}.exe", self.prefix);
        let exe = self.folder.path().join(&name);
        fs::copy(built_exe("tt-fake-process.exe"), &exe).expect("a copy of the fake");
        let mut command = Command::new(&exe);
        command
            .args(["--seconds", "60", "--children", &children.to_string()])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let started = Instant::now();
        let mut process = ChildProcess::spawn(&mut command).expect("the fake process");
        let mut ready = String::new();
        BufReader::new(process.stdout().expect("piped output"))
            .read_line(&mut ready)
            .expect("READY");
        let pids: Vec<u32> = ready
            .split_whitespace()
            .skip(1)
            .filter_map(|pid| pid.parse().ok())
            .collect();
        assert_eq!(pids.len(), children, "the fake reported: {ready}");
        let identity = ProcessIdentity {
            pid: process.pid(),
            created: process.created(),
        };
        let records = Snapshot::default().take().expect("process list");
        let children = pids
            .into_iter()
            .map(|pid| {
                assert!(process.owns(pid), "{pid} is not in the fake's job");
                records
                    .iter()
                    .find(|r| r.identity.pid == pid && r.parent_pid == identity.pid)
                    .expect("the child in the process list")
                    .identity
            })
            .collect();
        Fake {
            name,
            identity,
            children,
            started,
            _process: process,
        }
    }
}

pub fn alive(identity: ProcessIdentity) -> bool {
    let records = Snapshot::default().take().expect("process list");
    records.iter().any(|r| r.identity == identity)
}

/// The text of the `Started` field, as the app writes it.
fn started_text(created: u64) -> String {
    let ticks = created.checked_sub(UNIX_EPOCH_TICKS).expect("after 1970");
    let at = UNIX_EPOCH + Duration::from_nanos(ticks * 100);
    let t = tt_win::clock::local_time(at).expect("local time");
    format!(
        "Started: {}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

pub fn row(identity: ProcessIdentity) -> String {
    format!("proc-row-{}", identity.pid)
}

#[track_caller]
pub fn filter(desk: &Desk, window: &Window, text: &str) {
    retype(desk, window, "proc-search", text);
}

#[track_caller]
pub fn wait_row(window: &Window, identity: ProcessIdentity) {
    window.element(&row(identity));
}

/// Selects the row of an own process and opens its details; panics, having pressed nothing
/// destructive, unless they show its PID and creation time.
#[track_caller]
pub fn select_own(desk: &Desk, window: &Window, identity: ProcessIdentity) {
    let id = row(identity);
    window.click(desk, &id);
    wait_until("the row to be selected", || {
        window.element(&id).selected() == Some(true)
    });
    if window.try_element("proc-details").is_none() {
        window.press(desk, Modifiers::NONE, VK_ENTER);
    }
    let pid = format!("PID: {}", identity.pid);
    let started = started_text(identity.created);
    wait_until("the details of the fake process", || {
        window.has_item(&pid) && window.has_item(&started)
    });
    assert_eq!(window.element(&id).selected(), Some(true));
}

/// The PIDs written as `(PID n)`.
fn pids_in(text: &str) -> Vec<u32> {
    let mut pids: Vec<u32> = text
        .split("(PID ")
        .skip(1)
        .filter_map(|rest| rest.split(')').next()?.parse().ok())
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// The open dialog names exactly `expected` and `name`; otherwise it is cancelled and the
/// scenario fails.
#[track_caller]
pub fn check_dialog(desk: &Desk, window: &Window, name: &str, expected: &[ProcessIdentity]) {
    let title = window.element("dlg-title").name();
    let body = window.element("dlg-body").name();
    let mut wanted: Vec<u32> = expected.iter().map(|i| i.pid).collect();
    wanted.sort_unstable();
    let shown = pids_in(&body);
    if !title.contains(name) || shown != wanted || !expected.iter().all(|&i| alive(i)) {
        window.click(desk, "dlg-cancel");
        panic!("the dialog is not about the fake processes: cancelled");
    }
}

/// Presses a key that opens a dialog, on the keyboard chord of the test.
#[track_caller]
pub fn ask_to_end(desk: &Desk, window: &Window, own: ProcessIdentity, tree: bool) {
    let modifiers = Modifiers {
        shift: tree,
        ..Modifiers::NONE
    };
    window.press(desk, modifiers, VK_DELETE);
    let start = Instant::now();
    while window.try_element("dlg-confirm").is_none() {
        // the dialog, if any, is about the own row that is selected
        let shown = |id| window.try_element(id).map(|element| element.name());
        assert!(
            start.elapsed() < TIMEOUT,
            "no confirm button; the dialog says {:?}: {:?}, the focus is on {:?}; asked by \
             this test now, access to the own process is {:?}",
            shown("dlg-title"),
            shown("dlg-body"),
            window.focused_id(),
            tt_win::process::facts(own).map(|facts| facts.access)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[track_caller]
pub fn press_hotkey(desk: &Desk, window: &Window) {
    window.press(desk, CHORD, OPEN);
}
