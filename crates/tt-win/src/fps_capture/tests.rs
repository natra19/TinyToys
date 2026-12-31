//! Lifecycle with a stand-in child: this test binary, started again.

use std::io::Write;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use super::{Capture, CaptureError, CaptureEvent, Session};
use crate::handle::OwnedHandle;

const MODE: &str = "TT_FPS_STAND_IN";
const PATIENCE: Duration = Duration::from_secs(20);

/// Not a test by itself: does nothing unless started by `launch` below.
#[test]
fn stand_in() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let say = |text: &str| {
        let mut out = std::io::stdout();
        // a closed pipe ends the stand-in
        if out
            .write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            std::process::exit(9);
        }
    };
    let header = "\nApplication,TimeInSeconds,MsBetweenPresents\n";
    match mode.as_str() {
        "slow" => {
            say(header);
            loop {
                say("a.exe,1.0,16.5\n");
                sleep(Duration::from_millis(20));
            }
        }
        "silent" => sleep(Duration::from_secs(120)),
        "early" => {
            say(header);
            say("a.exe,1.0,16.5\na.exe,2.0,16.5\na.exe,3.0,16");
            std::process::exit(0);
        }
        "denied" => {
            eprintln!("error: failed to start trace session: access denied.");
            std::process::exit(6);
        }
        _ => std::process::exit(1),
    }
}

struct Run {
    capture: Capture,
    events: Receiver<CaptureEvent>,
    stops: Arc<AtomicUsize>,
    session: Session,
}

fn session() -> (Session, Arc<AtomicUsize>) {
    let stops = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&stops);
    let session = Session {
        stop: Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        owner: Arc::default(),
    };
    (session, stops)
}

fn launch_in(mode: &str, session: Session) -> (Capture, Receiver<CaptureEvent>) {
    let mut command = Command::new(std::env::current_exe().expect("own path"));
    command
        .args(["--exact", "fps_capture::tests::stand_in"])
        .args(["--nocapture", "--test-threads=1"])
        .env(MODE, mode);
    let (sender, events) = channel();
    let capture = Capture::launch(command, session, move |event| {
        // the test may have stopped listening
        let _ = sender.send(event);
    })
    .expect("stand-in starts");
    (capture, events)
}

fn launch(mode: &str) -> Run {
    let (session, stops) = session();
    let (capture, events) = launch_in(mode, session.clone());
    Run {
        capture,
        events,
        stops,
        session,
    }
}

/// Whether the process with this PID and creation time still runs.
fn running((pid, created): (u32, u64)) -> bool {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    // SAFETY: the handle is owned; the process is a child this test started.
    unsafe {
        let Ok(process) = OpenProcess(access, false, pid) else {
            return false;
        };
        let process = OwnedHandle(process);
        crate::focus::creation_time(process.0) == Some(created)
            && WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT
    }
}

fn next(events: &Receiver<CaptureEvent>) -> CaptureEvent {
    events.recv_timeout(PATIENCE).expect("an event")
}

fn ending(events: &Receiver<CaptureEvent>) -> (usize, CaptureError) {
    let mut frames = 0;
    loop {
        match next(events) {
            CaptureEvent::Frame(_) => frames += 1,
            CaptureEvent::Stopped(reason) => return (frames, reason),
        }
    }
}

#[test]
fn stop_ends_a_child_that_ignores_the_session_stop() {
    let mut run = launch("slow");
    assert!(matches!(next(&run.events), CaptureEvent::Frame(_)));
    let child = run.capture.identity;
    assert!(running(child));
    assert_eq!(
        run.stops.load(Ordering::SeqCst),
        1,
        "leftover stopped first"
    );

    let started = Instant::now();
    run.capture.stop();
    assert!(started.elapsed() < PATIENCE);
    assert!(!running(child));
    assert_eq!(run.stops.load(Ordering::SeqCst), 3);
    // no `Stopped` for a stop we asked for, and the sender is gone
    assert!(
        run.events
            .iter()
            .all(|event| matches!(event, CaptureEvent::Frame(_)))
    );
    run.capture.stop();
    assert_eq!(run.stops.load(Ordering::SeqCst), 3);
}

#[test]
fn drop_leaves_nothing_behind_even_without_output() {
    let run = launch("silent");
    let child = run.capture.identity;
    assert!(running(child));
    drop(run.capture);
    assert!(!running(child));
    assert_eq!(run.stops.load(Ordering::SeqCst), 3);
}

#[test]
fn dropping_an_old_capture_leaves_the_new_session_alone() {
    let old = launch("silent");
    let (new, _events) = launch_in("silent", old.session.clone());
    assert_eq!(old.stops.load(Ordering::SeqCst), 2);
    let child = old.capture.identity;
    drop(old.capture);
    assert_eq!(old.stops.load(Ordering::SeqCst), 2);
    assert!(!running(child));
    assert!(running(new.identity));
    drop(new);
    assert_eq!(old.stops.load(Ordering::SeqCst), 4);
}

#[test]
fn an_early_exit_is_ended_and_the_half_row_is_dropped() {
    let run = launch("early");
    assert_eq!(ending(&run.events), (2, CaptureError::Ended));
    assert!(!running(run.capture.identity));
}

#[test]
fn a_refusal_is_access_denied() {
    let run = launch("denied");
    assert_eq!(ending(&run.events), (0, CaptureError::AccessDenied));
}

#[test]
fn a_failure_before_any_output_is_a_start_error() {
    let run = launch("broken");
    assert_eq!(ending(&run.events), (0, CaptureError::Start));
}

#[test]
fn a_missing_program_is_a_start_error() {
    let (session, _) = session();
    let command = Command::new("Z:\\nowhere\\PresentMon.exe");
    let started = Capture::launch(command, session, |_| {});
    assert_eq!(started.err(), Some(CaptureError::Start));
    // the test binary has no PresentMon next to it
    assert_eq!(Capture::start(1, |_| {}).err(), Some(CaptureError::Start));
    assert_eq!(Capture::start(0, |_| {}).err(), Some(CaptureError::Start));
}

#[test]
fn a_session_that_appears_after_the_first_stop_is_stopped_once_the_process_is_gone() {
    let child = Arc::new(Mutex::new(None));
    let exists = Arc::new(AtomicBool::new(false));
    let (watched, left) = (child.clone(), exists.clone());
    let session = Session {
        // a living process starts its session right after a stop found none
        stop: Arc::new(move || {
            let child = *watched.lock().expect("identity");
            left.store(child.is_some_and(running), Ordering::SeqCst);
        }),
        owner: Arc::default(),
    };
    let (mut capture, _events) = launch_in("silent", session);
    *child.lock().expect("identity") = Some(capture.identity);
    capture.stop();
    assert!(!exists.load(Ordering::SeqCst), "the session stayed");
}

#[test]
fn a_leftover_session_is_stopped_only_while_nothing_is_captured() {
    let (session, stops) = session();
    session.stop_leftover();
    assert_eq!(stops.load(Ordering::SeqCst), 1);
    let (capture, _events) = launch_in("silent", session.clone());
    session.stop_leftover();
    assert_eq!(
        stops.load(Ordering::SeqCst),
        2,
        "only the one before the start"
    );
    drop(capture);
    session.stop_leftover();
    assert_eq!(stops.load(Ordering::SeqCst), 5);
}
