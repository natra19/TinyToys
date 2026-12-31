//! The whole module in a process of its own, with a real event loop, killed at random moments
//! while it autosaves. Without a screen: the testing backend.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use slint::{Timer, TimerMode};
use tt_core::notes::Document;
use tt_win::test_support::ChildProcess;

use super::*;

const CHILD_DATA: &str = "TT_NOTES_MODULE_CRASH_CHILD";
const KILLS: u32 = 12;
/// Longer than the pause after which a save starts.
const STEP: Duration = Duration::from_millis(700);

/// The highest `n` of a note reading `v1;` to `vn;` in any order; panics on anything else.
fn whole_version(body: &str) -> usize {
    let mut seen: Vec<usize> = body
        .split_terminator(';')
        .map(|part| part.strip_prefix('v').and_then(|n| n.parse().ok()))
        .map(|n| n.expect("a cut or mixed note"))
        .collect();
    seen.sort_unstable();
    assert!(body.is_empty() || body.ends_with(';'), "a cut note");
    assert!(
        seen.iter().copied().eq(1..=seen.len()),
        "parts lost or doubled"
    );
    seen.len()
}

fn highest_on_disk(notes: &Path) -> usize {
    std::fs::read_dir(notes)
        .into_iter()
        .flatten()
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        // a file being replaced can be out of reach for a moment
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|text| whole_version(&Document::parse(&text).body))
        .max()
        .unwrap_or(0)
}

/// Types one more part into the note, or makes the note.
fn step(module: &mut DeskNotes) {
    let mut typed = false;
    module.run(|engine| {
        if let Some(window) = engine.windows().first() {
            let next = window.text().matches(';').count() + 1;
            window.insert_text(&format!("v{next};")).expect("fits");
            typed = true;
        }
    });
    if !typed {
        module.on_action("new-note");
    }
}

#[test]
#[ignore = "entry point of the process that gets killed"]
fn crash_child() {
    let Some(root) = std::env::var_os(CHILD_DATA) else {
        return;
    };
    i_slint_backend_testing::init_integration_test_with_system_time();
    let (context, paths) = context(root.into());
    let mut module = DeskNotes::new(|_| Vec::new());
    module.start(context, &Settings::default()).expect("start");
    let timer = Timer::default();
    let notes = paths.notes_dir();
    timer.start(TimerMode::Repeated, STEP, move || {
        let mut out = std::io::stdout();
        writeln!(out, "saved {}", highest_on_disk(&notes)).expect("report");
        step(&mut module);
    });
    writeln!(std::io::stdout(), "\nready").expect("report");
    slint::run_event_loop().expect("event loop");
}

/// Runs the child for `time`, kills it and returns the most it saw saved.
fn run_and_kill(root: &Path, time: Duration) -> usize {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command
        .args(["module::tests::crash::crash_child", "--exact"])
        .args(["--ignored", "--nocapture"])
        .env(CHILD_DATA, root)
        .stdout(Stdio::piped());
    let mut child = ChildProcess::spawn(&mut command).expect("spawn");
    let mut output = BufReader::new(child.stdout().expect("piped"));
    let mut line = String::new();
    while line.trim() != "ready" {
        line.clear();
        assert!(output.read_line(&mut line).expect("read") > 0, "child died");
    }
    std::thread::sleep(time);
    // Kills exactly the job holding the process this test started.
    drop(child);
    let mut rest = String::new();
    output.read_to_string(&mut rest).expect("read");
    rest.lines()
        .filter_map(|l| l.strip_prefix("saved ")?.parse().ok())
        .max()
        .unwrap_or(0)
}

#[test]
fn killing_the_running_module_never_loses_saved_text() {
    let root = tempfile::tempdir().expect("temporary folder");
    let notes = context(root.path().into()).1.notes_dir();
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock");
    let mut random = seed.subsec_nanos() as u64;
    let mut floor = 0;
    for kill in 0..KILLS {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let time = Duration::from_millis(1500 + (random >> 33) % 1500);
        floor = floor.max(run_and_kill(root.path(), time));
        // the next start finishes what the kill interrupted
        drop(crate::store::Store::open(&context(root.path().into()).1).expect("recover"));
        let found = highest_on_disk(&notes);
        assert!(found >= floor, "kill {kill}: {floor} parts became {found}");
        floor = found;
    }
    eprintln!("module crash test: {KILLS} kills, {floor} parts kept");
    assert!(
        floor > 1,
        "nothing was saved in {KILLS} runs, so nothing was tested"
    );
}
