//! The process module against real processes. Only processes started here are ever ended or
//! changed, each inside a job that kills it when the test ends.

#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tt_core::perf::{Account, Priority, ProcessRecord, Unavailable};
use tt_win::process::{
    ProcessError, ProcessIdentity, Rights, Snapshot, Target, details, facts, icon,
};
use tt_win::test_support::ChildProcess;

const FAKE: &str = env!("CARGO_BIN_EXE_tt-fake-process");

struct Fake {
    process: ChildProcess,
    children: Vec<u32>,
}

impl Fake {
    fn start(arguments: &[&str]) -> Self {
        let mut command = Command::new(FAKE);
        command.args(arguments).stdout(Stdio::piped());
        let mut process = ChildProcess::spawn(&mut command).unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout().unwrap())
            .read_line(&mut line)
            .unwrap();
        let children = line
            .split_whitespace()
            .skip(1)
            .map(|pid| pid.parse().unwrap())
            .collect();
        Self { process, children }
    }

    fn identity(&self) -> ProcessIdentity {
        ProcessIdentity {
            pid: self.process.pid(),
            created: self.process.created(),
        }
    }
}

fn records() -> Vec<ProcessRecord> {
    Snapshot::default().take().unwrap()
}

fn listed(identity: ProcessIdentity) -> bool {
    records().iter().any(|r| r.identity == identity)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ends_the_held_child_and_reports_it_gone_afterwards() {
    let fake = Fake::start(&[]);
    let identity = fake.identity();
    assert!(listed(identity));
    let target = Target::open(identity, Rights::End).unwrap();
    target.end().unwrap();
    wait_until("child still listed as openable", || {
        matches!(Target::open(identity, Rights::End), Err(ProcessError::Gone))
    });
    assert!(matches!(target.end(), Err(ProcessError::Gone)));
}

#[test]
fn a_different_creation_time_ends_nothing() {
    let fake = Fake::start(&[]);
    let mut wrong = fake.identity();
    wrong.created += 1;
    for rights in [Rights::End, Rights::Change] {
        assert!(matches!(
            Target::open(wrong, rights),
            Err(ProcessError::Gone)
        ));
    }
    assert!(matches!(facts(wrong), Err(ProcessError::Gone)));
    assert!(matches!(details(wrong), Err(ProcessError::Gone)));
    assert!(listed(fake.identity()));
}

#[test]
fn an_exited_process_is_gone() {
    let fake = Fake::start(&["--seconds", "0"]);
    let identity = fake.identity();
    // The job handle of `fake` keeps the exited process object alive.
    wait_until("child did not exit", || !listed(identity));
    assert!(matches!(
        Target::open(identity, Rights::End),
        Err(ProcessError::Gone)
    ));
}

#[test]
fn priority_and_efficiency_go_there_and_back() {
    let fake = Fake::start(&[]);
    let target = Target::open(fake.identity(), Rights::Change).unwrap();
    for priority in [
        Priority::High,
        Priority::AboveNormal,
        Priority::Low,
        Priority::BelowNormal,
    ] {
        target.set_priority(priority).unwrap();
        assert_eq!(target.priority().unwrap(), priority);
    }
    assert!(!target.efficiency_mode().unwrap());
    target.set_efficiency(true, None).unwrap();
    assert!(target.efficiency_mode().unwrap());
    assert_eq!(target.priority().unwrap(), Priority::Low);
    assert_eq!(details(fake.identity()).unwrap().efficiency_mode, Ok(true));
    target
        .set_efficiency(false, Some(Priority::BelowNormal))
        .unwrap();
    assert!(!target.efficiency_mode().unwrap());
    assert_eq!(target.priority().unwrap(), Priority::BelowNormal);
    target.set_efficiency(true, None).unwrap();
    target.set_efficiency(false, None).unwrap();
    assert_eq!(target.priority().unwrap(), Priority::Normal);
}

#[test]
fn a_handle_without_the_right_changes_nothing() {
    let fake = Fake::start(&[]);
    let end_only = Target::open(fake.identity(), Rights::End).unwrap();
    assert!(matches!(
        end_only.set_priority(Priority::Low),
        Err(ProcessError::AccessDenied)
    ));
    assert_eq!(end_only.priority().unwrap(), Priority::Normal);
}

#[test]
fn the_system_process_and_this_process_are_refused() {
    let system = records().into_iter().find(|r| r.identity.pid == 4).unwrap();
    // Only an open attempt: nothing is ever ended here.
    let refused = Target::open(system.identity, Rights::End);
    assert!(matches!(
        refused,
        Err(ProcessError::Critical | ProcessError::AccessDenied)
    ));
    let own = records()
        .into_iter()
        .find(|r| r.identity.pid == std::process::id())
        .unwrap();
    assert!(matches!(
        Target::open(own.identity, Rights::End),
        Err(ProcessError::Critical)
    ));
    let facts = facts(system.identity).unwrap();
    assert_eq!(facts.access, Err(Unavailable::Protected));
}

#[test]
fn facts_and_details_describe_the_child() {
    let fake = Fake::start(&["--seconds", "59"]);
    let facts = facts(fake.identity()).unwrap();
    assert_eq!(
        facts.path.unwrap().file_name().unwrap(),
        std::path::Path::new(FAKE).file_name().unwrap()
    );
    assert_eq!(facts.account, Ok(Account::You));
    assert!(facts.elevated.is_ok());
    assert!(!facts.critical);
    assert_eq!(facts.access, Ok(()));
    let details = details(fake.identity()).unwrap();
    assert!(details.command_line.unwrap().ends_with("--seconds 59"));
    assert_eq!(details.priority, Ok(Priority::Normal));
    assert_eq!(details.efficiency_mode, Ok(false));
}

#[test]
fn children_are_found_by_parent_and_can_be_ended() {
    let fake = Fake::start(&["--children", "2"]);
    let parent = fake.identity();
    let children: Vec<ProcessRecord> = records()
        .into_iter()
        .filter(|r| r.parent_pid == parent.pid && r.identity.created > parent.created)
        .filter(|r| r.name == "tt-fake-process.exe")
        .collect();
    let mut found: Vec<u32> = children.iter().map(|r| r.identity.pid).collect();
    let mut told = fake.children.clone();
    found.sort_unstable();
    told.sort_unstable();
    assert_eq!(found, told);
    for child in &children {
        assert!(fake.process.owns(child.identity.pid));
        Target::open(child.identity, Rights::End)
            .unwrap()
            .end()
            .unwrap();
    }
    wait_until("children still listed", || {
        children.iter().all(|c| !listed(c.identity))
    });
    assert!(listed(parent));
}

#[test]
fn executables_have_icons_and_other_files_have_none() {
    let windows = std::env::var_os("SystemRoot").unwrap();
    let explorer = std::path::Path::new(&windows).join("explorer.exe");
    std::thread::spawn(move || {
        let found = icon(&explorer, 32).unwrap().unwrap();
        assert_eq!((found.width, found.height), (32, 32));
        assert_eq!(found.rgba.len(), 32 * 32 * 4);
        let alpha = |i: usize| found.rgba[i * 4 + 3];
        assert!((0..32 * 32).any(|i| alpha(i) == 0));
        assert!((0..32 * 32).any(|i| alpha(i) == 255));
    })
    .join()
    .unwrap();
    let missing = std::path::Path::new(&windows).join("tt-no-such-file.exe");
    assert!(!matches!(icon(&missing, 32), Ok(Some(_))));
}

#[test]
fn ending_a_process_that_is_exiting_reads_as_gone() {
    for _ in 0..10 {
        let fake = Fake::start(&[]);
        let target = Target::open(fake.identity(), Rights::End).unwrap();
        target.end().unwrap();
        // at once, while it may not be signalled yet
        assert!(matches!(target.end(), Err(ProcessError::Gone)));
    }
}

#[test]
fn the_own_image_and_the_windows_folder_come_from_windows() {
    let own = tt_win::process::own_image_path().unwrap();
    assert_eq!(
        own.file_name(),
        std::env::current_exe().unwrap().file_name()
    );
    let windows = tt_win::process::windows_directory().unwrap();
    assert!(windows.join("System32").join("ntdll.dll").is_file());
}
