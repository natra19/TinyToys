//! A process that saves in a loop is killed at random moments; after every kill each note is a
//! whole old or new version, and nothing it was told was saved is lost.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use desk_notes::store::{EntryState, Store};
use tt_core::AppPaths;
use tt_core::notes::{Document, NoteId};
use tt_core::paths::Environment;
use tt_win::test_support::ChildProcess;

const CHILD_DATA: &str = "TT_NOTES_CRASH_CHILD";
const KILLS: u32 = 300;
const NOTES: usize = 3;
const MAX_DELAY_MICROS: u64 = 40_000;

fn paths(root: std::ffi::OsString) -> AppPaths {
    let environment = Environment {
        data_dir: Some(root),
        ..Environment::default()
    };
    AppPaths::resolve(&environment).expect("paths")
}

fn id(note: usize) -> NoteId {
    format!("20261226-101500-{note:04x}").parse().expect("id")
}

/// Every byte depends on the version, so a mix or a cut cannot pass for a version.
fn body(note: usize, version: u64) -> String {
    let lines = 20 + (version as usize * 997 + note * 131) % 4000;
    let mut body = format!("version {version}\r\n");
    for line in 0..lines {
        body.push_str(&format!("{note} {version} {line} ghi chú\r\n"));
    }
    body.push_str("end");
    body
}

fn version_of(note: usize, document: &Document) -> u64 {
    let version = document
        .body
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("version ")?.parse().ok())
        .expect("a note without its first line");
    assert!(
        document.body == body(note, version),
        "note {note} is not a whole version {version}"
    );
    version
}

#[test]
#[ignore = "entry point of the process that gets killed"]
fn crash_child() {
    let Some(root) = std::env::var_os(CHILD_DATA) else {
        return;
    };
    let store = Store::open(&paths(root)).expect("open");
    let mut stamps = Vec::new();
    let mut version = 0;
    for note in 0..NOTES {
        let loaded = store.load(id(note)).expect("load");
        version = version.max(version_of(note, &loaded.document));
        stamps.push(loaded.stamp);
    }
    let now = id(0).created();
    let mut out = std::io::stdout();
    writeln!(out, "\nready").expect("report");
    loop {
        version += 1;
        let note = (version % NOTES as u64) as usize;
        let mut document = store.load(id(note)).expect("load").document;
        document.body = body(note, version);
        stamps[note] = store
            .save(id(note), &document, Some(stamps[note]))
            .expect("save");
        writeln!(out, "saved {note} {version}").expect("report");
        if version % 7 == 0 {
            let trashed = store.move_to_trash(id(note), now).expect("delete");
            store.restore(trashed).expect("restore");
        }
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

/// Runs the child until a random moment, kills it and returns what it reported as saved.
fn run_and_kill(root: &std::path::Path, random: &mut Random) -> Vec<(usize, u64)> {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command
        .args(["crash_child", "--exact", "--ignored", "--nocapture"])
        .env(CHILD_DATA, root)
        .stdout(Stdio::piped());
    let mut child = ChildProcess::spawn(&mut command).expect("spawn");
    let mut output = BufReader::new(child.stdout().expect("piped"));
    let mut line = String::new();
    while line.trim() != "ready" {
        line.clear();
        assert!(output.read_line(&mut line).expect("read") > 0, "child died");
    }
    thread::sleep(Duration::from_micros(random.below(MAX_DELAY_MICROS)));
    // Kills exactly the job holding the process this test started.
    drop(child);
    let mut rest = String::new();
    output.read_to_string(&mut rest).expect("read");
    rest.split_inclusive('\n')
        .filter(|l| l.ends_with('\n'))
        .filter_map(|l| {
            let mut words = l.strip_prefix("saved ")?.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect()
}

#[test]
fn killing_a_saving_process_never_loses_or_mixes_a_note() {
    let root = tempfile::tempdir().expect("temporary folder");
    let paths = paths(root.path().into());
    let store = Store::open(&paths).expect("open");
    for note in 0..NOTES {
        let document = Document {
            body: body(note, 0),
            ..Document::default()
        };
        store.save(id(note), &document, None).expect("save");
    }
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock");
    let mut random = Random(seed.as_nanos() as u64 | 1);
    let started = Instant::now();
    let mut floor = [0u64; NOTES];
    let (mut saves, mut unfinished, mut restored_from_trash) = (0, 0, 0);

    for kill in 0..KILLS {
        for (note, version) in run_and_kill(root.path(), &mut random) {
            floor[note] = version;
            saves += 1;
        }
        let leftovers = std::fs::read_dir(paths.notes_dir())
            .expect("read")
            .filter(|e| {
                let name = e.as_ref().expect("entry").file_name();
                name.to_string_lossy().contains(".tt-")
            })
            .count();
        unfinished += usize::from(leftovers > 0);
        let store = Store::open(&paths).expect("recover");
        for (note, floor) in floor.iter_mut().enumerate() {
            // A kill between delete and restore leaves the note in Trash, whole.
            if store.load(id(note)).is_err() {
                store
                    .restore(id(note))
                    .expect("in Trash if not among the notes");
                restored_from_trash += 1;
            }
            let loaded = store.load(id(note)).expect("load");
            let version = version_of(note, &loaded.document);
            assert!(
                version >= *floor,
                "kill {kill}: note {note} went back from {floor} to {version}"
            );
            *floor = version;
        }
        assert_eq!(store.list().expect("list").len(), NOTES, "kill {kill}");
    }

    let kept = Store::open(&paths).expect("open").trash().expect("trash");
    let whole = kept
        .iter()
        .filter(|e| matches!(&e.state, EntryState::Readable { body, .. } if body.ends_with("end")))
        .count();
    eprintln!(
        "crash test: {KILLS} kills in {:.1?}, {saves} acknowledged saves, {unfinished} kills left \
         files behind, {restored_from_trash} between delete and restore, {} extra copies in \
         Trash ({whole} whole)",
        started.elapsed(),
        kept.len()
    );
}
