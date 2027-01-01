//! Ending against real processes. Only processes started here are ever ended, each inside a
//! job that kills it when the test ends.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tt_core::perf::ProcessRecord;
use tt_win::process::Snapshot;
use tt_win::test_support::ChildProcess;

use super::*;
use crate::rules::Refusal;

/// `tt-fake-process` belongs to `tt-win`, so cargo does not build it for this package.
fn fake_binary() -> &'static Path {
    static BUILT: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, path) = BUILT.get_or_init(|| {
        // the test binary is in <target>/<profile>/deps
        let test = std::env::current_exe().unwrap();
        let profile = test.parent().unwrap().parent().unwrap();
        let mut build = Process::new(env!("CARGO"));
        build
            .args(["build", "-j4", "-p", "tt-win", "--features", "test-support"])
            .args(["--bin", "tt-fake-process", "--target-dir"])
            .arg(profile.parent().unwrap())
            .current_dir(env!("CARGO_MANIFEST_DIR"));
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        assert!(build.status().unwrap().success());
        let folder = tempfile::tempdir().unwrap();
        let name = format!("tt-perf-fake-{}.exe", std::process::id());
        let copy = folder.path().join(name);
        std::fs::copy(profile.join("tt-fake-process.exe"), &copy).unwrap();
        (folder, copy)
    });
    path
}

struct Fake {
    process: ChildProcess,
}

impl Fake {
    fn start(children: u32) -> Self {
        Self::start_from(fake_binary(), children)
    }

    fn start_from(binary: &Path, children: u32) -> Self {
        let mut command = Process::new(binary);
        command
            .args(["--children", &children.to_string()])
            .stdout(Stdio::piped());
        let mut process = ChildProcess::spawn(&mut command).unwrap();
        let mut ready = String::new();
        BufReader::new(process.stdout().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert!(ready.starts_with("READY"));
        Self { process }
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

fn wait_gone(processes: &[ProcessIdentity]) {
    let start = Instant::now();
    while processes.iter().any(|&p| listed(p)) {
        assert!(start.elapsed() < Duration::from_secs(10), "still running");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Our executable as the tests pretend it: a file no process runs from, so that the fakes are
/// never "ours" by chance.
fn actions() -> Actions {
    actions_of(PathBuf::from(r"Z:\no-such-folder\tinytoys.exe"))
}

fn actions_of(own_exe: PathBuf) -> Actions {
    Actions::new(
        Guard::new(Some(own_exe)),
        Restores::default(),
        Arc::new(|_| {}),
    )
}

fn listing(reply: Option<Reply>) -> Vec<ProcessIdentity> {
    match reply {
        Some(Reply::EndReady(_, listed)) => listed.into_iter().map(|(id, _)| id).collect(),
        other => panic!("not ready: {other:?}"),
    }
}

fn ended(reply: Option<Reply>) -> (usize, usize) {
    match reply {
        Some(Reply::Ended {
            ended, not_ended, ..
        }) => (ended, not_ended),
        other => panic!("not ended: {other:?}"),
    }
}

fn prepare(actions: &mut Actions, request: u64, scope: EndScope) -> Option<Reply> {
    actions.act(Command::Prepare(request, scope))
}

#[test]
fn ends_exactly_the_confirmed_process_and_only_once() {
    let (fake, other) = (Fake::start(0), Fake::start(0));
    let mut actions = actions();
    let scope = EndScope::Tasks(vec![fake.identity()]);
    assert_eq!(listing(prepare(&mut actions, 1, scope)), [fake.identity()]);
    assert_eq!(ended(actions.act(Command::Confirm(1))), (1, 0));
    wait_gone(&[fake.identity()]);
    assert!(listed(other.identity()));
    assert!(actions.act(Command::Confirm(1)).is_none());
}

#[test]
fn ends_a_tree_of_three_and_nothing_else() {
    let (tree, other) = (Fake::start(2), Fake::start(0));
    let mut actions = actions();
    let members = listing(prepare(&mut actions, 1, EndScope::Tree(tree.identity())));
    assert_eq!(members.len(), 3);
    assert_eq!(members[0], tree.identity());
    assert!(members.iter().all(|m| tree.process.owns(m.pid)));
    assert_eq!(ended(actions.act(Command::Confirm(1))), (3, 0));
    wait_gone(&members);
    assert!(listed(other.identity()));
}

#[test]
fn cancel_and_a_foreign_request_end_nothing() {
    let fake = Fake::start(0);
    let mut actions = actions();
    let scope = EndScope::Tasks(vec![fake.identity()]);
    listing(prepare(&mut actions, 7, scope.clone()));
    assert!(actions.act(Command::Confirm(6)).is_none());
    assert!(actions.act(Command::Cancel(7)).is_none());
    assert!(actions.act(Command::Confirm(7)).is_none());
    // a newer request replaces the pending one
    listing(prepare(&mut actions, 8, scope.clone()));
    listing(prepare(&mut actions, 9, scope));
    assert!(actions.act(Command::Confirm(8)).is_none());
    drop(actions);
    assert!(listed(fake.identity()));
}

#[test]
fn a_different_creation_time_ends_nothing() {
    let fake = Fake::start(0);
    let mut wrong = fake.identity();
    wrong.created += 1;
    let mut actions = actions();
    for scope in [EndScope::Tasks(vec![wrong]), EndScope::Tree(wrong)] {
        assert!(matches!(
            prepare(&mut actions, 1, scope),
            Some(Reply::EndBlocked(1, Blocked::Gone))
        ));
        assert!(actions.act(Command::Confirm(1)).is_none());
    }
    assert!(listed(fake.identity()));
}

#[test]
fn a_member_that_exited_by_itself_is_not_counted() {
    let (exits, stays) = (Fake::start(0), Fake::start(0));
    let mut actions = actions();
    let scope = EndScope::Tasks(vec![exits.identity(), stays.identity()]);
    listing(prepare(&mut actions, 1, scope));
    let gone = exits.identity();
    drop(exits);
    wait_gone(&[gone]);
    assert_eq!(ended(actions.act(Command::Confirm(1))), (1, 0));
}

/// A copy of the fake in a file of its own, which a test declares to be our executable.
fn helper() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let helper = folder.path().join("tt-perf-helper.exe");
    std::fs::copy(fake_binary(), &helper).unwrap();
    // the case differs from the path Windows reports
    let own_exe = PathBuf::from(helper.to_string_lossy().to_uppercase());
    (folder, helper, own_exe)
}

#[test]
fn a_refused_member_of_a_group_is_left_alive_and_counted() {
    let (_folder, binary, own_exe) = helper();
    let (kept, ends) = (Fake::start_from(&binary, 0), Fake::start(0));
    let mut actions = actions_of(own_exe);
    let scope = EndScope::Tasks(vec![kept.identity(), ends.identity()]);
    assert_eq!(listing(prepare(&mut actions, 1, scope)), [ends.identity()]);
    assert_eq!(ended(actions.act(Command::Confirm(1))), (1, 1));
    wait_gone(&[ends.identity()]);
    assert!(listed(kept.identity()));
}

#[test]
fn a_process_of_our_executable_is_refused() {
    let (_folder, binary, own_exe) = helper();
    let fake = Fake::start_from(&binary, 0);
    let mut actions = actions_of(own_exe);
    let refused = Blocked::Refused(Refusal::Critical);
    for scope in [
        EndScope::Tasks(vec![fake.identity()]),
        EndScope::Tree(fake.identity()),
    ] {
        match prepare(&mut actions, 1, scope) {
            Some(Reply::EndBlocked(1, reason)) => assert_eq!(reason, refused),
            other => panic!("not blocked: {other:?}"),
        }
    }
    assert!(matches!(
        actions.act(Command::Efficiency(fake.identity(), true)),
        Some(Reply::Changed(_, Err(reason))) if reason == refused
    ));
    assert!(listed(fake.identity()));
}

#[test]
fn efficiency_mode_off_restores_the_priority_seen_before() {
    let fake = Fake::start(0);
    let mut actions = actions();
    let identity = fake.identity();
    let priority = || tt_win::process::details(identity).unwrap().priority;
    let mut change = |command| {
        assert!(matches!(
            actions.act(command),
            Some(Reply::Changed(_, Ok(())))
        ));
    };
    change(Command::Priority(identity, Priority::BelowNormal));
    change(Command::Efficiency(identity, true));
    change(Command::Efficiency(identity, true));
    assert_eq!(priority(), Ok(Priority::Low));
    change(Command::Efficiency(identity, false));
    assert_eq!(priority(), Ok(Priority::BelowNormal));
}

#[test]
fn a_stopped_thread_does_nothing_that_is_still_queued() {
    let fake = Fake::start(0);
    let (commands, queue) = mpsc::channel();
    let scope = EndScope::Tasks(vec![fake.identity()]);
    commands.send(Command::Prepare(1, scope)).unwrap();
    commands.send(Command::Confirm(1)).unwrap();
    drop(commands);
    actions().run(queue, &AtomicBool::new(true));
    assert!(listed(fake.identity()));
}

#[test]
fn a_process_named_in_the_dialog_is_ended_though_its_parent_exited() {
    let tree = Fake::start(1);
    let mut actions = actions();
    let members = listing(prepare(&mut actions, 1, EndScope::Tree(tree.identity())));
    assert_eq!(members.len(), 2);
    // the root exits alone; its child lives on as an orphan
    let root = tt_win::process::Target::open(members[0], Rights::End).unwrap();
    root.end().unwrap();
    wait_gone(&members[..1]);
    assert!(listed(members[1]));
    assert_eq!(ended(actions.act(Command::Confirm(1))), (1, 0));
    wait_gone(&members[1..]);
}

#[test]
fn the_icon_cache_drops_the_oldest_at_its_bound() {
    let key = |number: usize| (PathBuf::from(format!("app-{number}.exe")), 16);
    let mut icons = Icons::default();
    for number in 0..MAX_ICONS + 3 {
        icons.get(key(number), |_| None);
    }
    assert_eq!(icons.known.len(), MAX_ICONS);
    let mut read_again = |number| {
        let mut read = false;
        icons.get(key(number), |_| {
            read = true;
            None
        });
        read
    };
    assert!(!read_again(MAX_ICONS + 2));
    assert!(read_again(0));
}
