//! A loopback server instead of the real ones, and a small program built here instead of the
//! engine. Nothing is downloaded and the engine is never run.

mod fake;
mod h3;
mod render;
mod server;

use std::fs;
use std::time::{Duration, Instant};

use tt_core::capture::Picture;

use super::child::run_within;
use super::plan::{FOLDER, Plan, from_hex};
use super::*;
use crate::http::Cancel;
use fake::Setup;
use server::Answer;

fn picture(width: u32, height: u32) -> Picture {
    Picture::new(width, height, vec![255; (width * height * 4) as usize]).expect("size")
}

fn install(engine: &Tesseract) -> Result<(), InstallError> {
    engine.install(&Cancel::new(), &mut |_, _| {})
}

/// Installs and removals take one process-wide lock, so these tests take turns.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn nothing_left(setup: &Setup) -> bool {
    fs::read_dir(setup.root()).map_or(true, |mut entries| entries.next().is_none())
}

#[test]
fn installs_checks_reads_and_removes() {
    let _turn = turn();
    let setup = Setup::new("echo");
    let engine = setup.engine();
    assert_eq!(engine.status(), Status::NotInstalled);
    assert!(matches!(
        engine.read(&picture(2, 2), &Cancel::new()),
        Err(RunError::NotInstalled)
    ));

    let mut seen = (0, 0);
    engine
        .install(&Cancel::new(), &mut |done, total| seen = (done, total))
        .expect("installed");
    assert_eq!(seen, (engine.download_size(), engine.download_size()));
    assert_eq!(engine.status(), Status::Installed);
    assert!(!setup.root().join(format!("{FOLDER}.partial")).exists());
    assert!(engine.licences().iter().all(|licence| licence.is_file()));

    let text = engine.read(&picture(3, 2), &Cancel::new()).expect("read");
    // Doubled, over stdin; our environment is not passed on.
    assert_eq!(
        text,
        "Tiếng Việt\n6x4 stdin stdout --tessdata-dir tessdata -l vie\nclean"
    );

    engine.remove().expect("removed");
    assert_eq!(engine.status(), Status::NotInstalled);
    assert!(nothing_left(&setup));
}

#[test]
fn installs_nothing_from_a_bad_server() {
    let _turn = turn();
    type Check = fn(&InstallError) -> bool;
    let cases: [(Answer, Check); 6] = [
        (Answer::Altered, |e| matches!(e, InstallError::Mismatch)),
        (Answer::Cut, |e| {
            matches!(e, InstallError::Mismatch | InstallError::Network(_))
        }),
        (Answer::Longer, |e| matches!(e, InstallError::Mismatch)),
        (Answer::Redirect, |e| {
            matches!(e, InstallError::Refused(302))
        }),
        (Answer::Forbidden, |e| {
            matches!(e, InstallError::Refused(403))
        }),
        (Answer::WithoutRange, |e| {
            matches!(e, InstallError::Refused(200))
        }),
    ];
    for (answer, expected) in cases {
        let setup = Setup::new("echo");
        setup.server.answer(answer);
        let error = install(&setup.engine()).expect_err("refused");
        assert!(expected(&error), "{answer:?}: {error:?}");
        assert_eq!(setup.engine().status(), Status::NotInstalled);
        assert!(nothing_left(&setup), "{answer:?}");
    }
}

#[test]
fn cancels_a_stalled_download_and_starts_anew() {
    let _turn = turn();
    let setup = Setup::new("echo");
    setup.server.answer(Answer::Stall);
    let engine = setup.engine();
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    let started = Instant::now();
    let error = std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stopper.cancel();
        });
        engine.install(&cancel, &mut |_, _| {})
    })
    .expect_err("cancelled");
    assert!(matches!(error, InstallError::Cancelled), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(nothing_left(&setup));

    // What an earlier run left half done is thrown away.
    let partial = setup.root().join(format!("{FOLDER}.partial"));
    fs::create_dir_all(&partial).expect("folder");
    fs::write(partial.join("mode"), "stale").expect("file");
    setup.server.answer(Answer::Good);
    install(&engine).expect("installed");
    assert_eq!(engine.status(), Status::Installed);
}

#[test]
fn does_not_start_changed_or_added_files() {
    let _turn = turn();
    let setup = Setup::new("echo");
    let engine = setup.engine();
    install(&engine).expect("installed");
    let folder = setup.root().join(FOLDER);
    let read = || engine.read(&picture(2, 2), &Cancel::new());

    fs::write(folder.join("planted.dll"), "x").expect("file");
    assert!(matches!(read(), Err(RunError::Damaged)));
    fs::remove_file(folder.join("planted.dll")).expect("removed");

    // Same length, other content.
    fs::write(folder.join("mode"), "hang").expect("file");
    assert!(matches!(read(), Err(RunError::Damaged)));
}

#[test]
fn removes_only_its_own_files() {
    let _turn = turn();
    let setup = Setup::new("echo");
    let engine = setup.engine();
    install(&engine).expect("installed");
    let folder = setup.root().join(FOLDER);
    fs::write(folder.join("tessdata/mine.txt"), "keep").expect("file");
    engine.remove().expect("removed");
    assert_eq!(engine.status(), Status::NotInstalled);
    assert!(folder.join("tessdata/mine.txt").is_file());
    assert!(!folder.join("mode").exists() && !folder.join("fake.exe").exists());
}

#[test]
fn ends_a_program_that_fails_hangs_or_floods() {
    let _turn = turn();
    let run = |mode: &'static str, cancel: Cancel, limit: Duration| {
        let setup = Setup::new(mode);
        install(&setup.engine()).expect("installed");
        let started = Instant::now();
        let folder = setup.root().join(FOLDER);
        // A large picture: the program that reads nothing must not block the writer.
        let result = run_within(&folder, &setup.plan(), &picture(900, 900), &cancel, limit);
        assert!(started.elapsed() < Duration::from_secs(20), "{mode}");
        // The process is gone, or its folder could not be emptied.
        setup.engine().remove().expect("removed");
        result
    };
    let long = Duration::from_secs(30);
    assert!(matches!(
        run("crash", Cancel::new(), long),
        Err(RunError::Failed(3))
    ));
    assert!(matches!(
        run("hang", Cancel::new(), Duration::from_millis(300)),
        Err(RunError::TimedOut)
    ));
    assert!(matches!(
        run("flood", Cancel::new(), long),
        Err(RunError::TooMuchText)
    ));
    let cancel = Cancel::new();
    let stopper = cancel.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        stopper.cancel();
    });
    assert!(matches!(
        run("hang", cancel, long),
        Err(RunError::Cancelled)
    ));
    later.join().expect("canceller");
}

#[test]
fn refuses_a_missing_runtime_and_a_huge_picture() {
    let cancel = Cancel::new();
    let mut plan = Plan::published();
    let folder = std::env::temp_dir();
    let huge = Picture::new(8000, 5001, vec![0; 8000 * 5001 * 4]).expect("size");
    assert!(matches!(
        run_within(&folder, &plan, &huge, &cancel, Duration::ZERO),
        Err(RunError::PictureTooLarge)
    ));
    plan.runtime = &["tinytoys-no-such.dll"];
    assert!(matches!(
        run_within(&folder, &plan, &picture(2, 2), &cancel, Duration::ZERO),
        Err(RunError::RuntimeMissing)
    ));
}

#[test]
fn downloads_only_over_https_from_the_two_fixed_places() {
    let plan = Plan::published();
    for file in &plan.files {
        let source = &file.source;
        assert!(source.https && source.port == 443);
        assert!(["api.nuget.org", "raw.githubusercontent.com"].contains(&source.host.as_str()));
        assert_ne!(file.sha256, [0; 32], "{}", file.name);
    }
    // About the 16 MB the offer names.
    let total: u64 = plan.files.iter().map(|file| file.packed_size()).sum();
    assert_eq!(total, 16_282_164);
    assert_eq!(from_hex("zz"), [0; 32]);
}

#[test]
fn a_file_of_someone_else_is_found_before_anything_is_downloaded() {
    let _turn = turn();
    let setup = Setup::new("echo");
    let engine = setup.engine();
    install(&engine).expect("installed");
    let folder = setup.root().join(FOLDER);
    fs::write(folder.join("notes.txt"), "mine").expect("file");
    engine.remove().expect("removed");

    let mut asked = false;
    let error = engine
        .install(&Cancel::new(), &mut |_, _| asked = true)
        .expect_err("in the way");
    assert!(
        matches!(&error, InstallError::Occupied(found) if *found == folder),
        "{error:?}"
    );
    assert!(!error.to_string().contains("ocr"), "no path in the message");
    assert!(!asked, "nothing was downloaded");
    assert!(
        folder.join("notes.txt").is_file(),
        "nothing foreign is deleted"
    );

    fs::remove_file(folder.join("notes.txt")).expect("moved away");
    install(&engine).expect("installed");
}
