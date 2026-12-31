//! Cancel at every stage, repeated, and what is left behind.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

use super::server::{Server, deaf, ok, send_raw, stall};
use super::*;

#[derive(Clone, Copy, Debug)]
enum Stage {
    Before,
    Resolving,
    Connecting,
    Securing,
    Sending,
    Waiting,
    Downloading,
    /// At a moment that has nothing to do with the request's progress.
    Anywhere,
}

const STAGES: [Stage; 8] = [
    Stage::Before,
    Stage::Resolving,
    Stage::Connecting,
    Stage::Securing,
    Stage::Sending,
    Stage::Waiting,
    Stage::Downloading,
    Stage::Anywhere,
];

struct Servers {
    web: Server,
    deaf: Server,
}

fn servers() -> Servers {
    Servers {
        web: Server::plain(|head, stream| {
            if head.starts_with(b"GET /half") {
                send_raw(stream, b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc")?;
                stall(stream)
            } else if head.starts_with(b"GET /quick") {
                ok(stream, b"quick")
            } else {
                stall(stream)
            }
        }),
        deaf: deaf(),
    }
}

/// Cancels one request at `stage` and returns how long it took to come back.
fn cancel_at(session: &Session, servers: &Servers, stage: Stage, round: u32) -> Duration {
    let cancel = Cancel::new();
    let mut request = request(servers.web.port, "/silent");
    let mut phase_to_cancel = None;
    match stage {
        Stage::Before => cancel.cancel(),
        Stage::Resolving => {
            request.host = "-.".to_owned();
            phase_to_cancel = Some(Phase::Resolving);
        }
        Stage::Connecting => {
            // Nothing listens on port 1; Windows retries for about two seconds.
            request.port = 1;
            phase_to_cancel = Some(Phase::Connecting);
        }
        Stage::Securing => {
            request.https = true;
            request.port = servers.deaf.port;
            phase_to_cancel = Some(Phase::Securing);
        }
        Stage::Sending => {
            request.method = "POST".to_owned();
            request.port = servers.deaf.port;
            request.body = vec![BodyPart::Bytes(vec![0; 32 * 1024 * 1024])];
        }
        Stage::Waiting => phase_to_cancel = Some(Phase::Waiting),
        Stage::Downloading => request.target = "/half".to_owned(),
        Stage::Anywhere => request.target = "/quick".to_owned(),
    }
    let (when, wake) = channel::<Duration>();
    let other = cancel.clone();
    let canceller = std::thread::spawn(move || {
        let Ok(delay) = wake.recv() else {
            return None;
        };
        std::thread::sleep(delay);
        let at = Instant::now();
        other.cancel();
        Some(at)
    });
    match stage {
        Stage::Sending => when.send(Duration::from_millis(30)).expect("canceller"),
        Stage::Anywhere => when
            .send(Duration::from_micros(u64::from(round % 40) * 100))
            .expect("canceller"),
        _ => {}
    }
    let mut started = Instant::now();
    let result = session.send(&request, &cancel, &mut |phase| {
        if Some(phase) == phase_to_cancel {
            started = Instant::now();
            cancel.cancel();
        }
    });
    let result = result.and_then(|mut response| {
        if matches!(stage, Stage::Downloading) {
            assert_eq!(response.chunk()?, Some(&b"abc"[..]));
            when.send(Duration::from_millis(5)).expect("canceller");
        }
        body(&mut response)
    });
    drop(when);
    if let Some(at) = canceller.join().expect("canceller") {
        started = at;
    }
    let took = started.elapsed();
    match result {
        Err(error) => assert_eq!(
            error.kind,
            HttpErrorKind::Cancelled,
            "{stage:?} {round} {error:?} {took:?}"
        ),
        // It may finish before the cancel, and a name that fails at once may beat it.
        Ok(_) => assert!(matches!(stage, Stage::Anywhere), "{stage:?} answered"),
    }
    drop(request);
    assert_contexts_freed(&cancel);
    took
}

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: the pseudo handle of this process and a valid out-pointer.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }.expect("handle count");
    count
}

fn run(rounds: u32) {
    let servers = servers();
    let session = Session::new().expect("session");
    for stage in STAGES {
        let mut worst = Duration::ZERO;
        for round in 0..rounds {
            worst = worst.max(cancel_at(&session, &servers, stage, round));
        }
        println!(
            "{stage:?}: {rounds} rounds, worst {worst:?}, {} handles",
            handles()
        );
        // Well under the request timeout of 20 s, with room for a loaded machine.
        assert!(worst < Duration::from_secs(5), "{stage:?}: {worst:?}");
    }
}

#[test]
fn cancel_returns_at_once_at_every_stage_and_frees_everything() {
    run(8);
}

#[test]
#[ignore = "long"]
fn cancel_many_times() {
    run(300);
    println!("before settling: {} handles", handles());
    std::thread::sleep(Duration::from_secs(60));
    println!("after 60 s: {} handles", handles());
}

#[test]
fn a_cancel_stops_every_later_request_too() {
    let cancel = Cancel::new();
    cancel.cancel();
    assert!(cancel.is_cancelled());
    let session = Session::new().expect("session");
    for _ in 0..2 {
        let result = session.send(&request(1, "/"), &cancel, &mut |_| {});
        assert_eq!(kind(result), HttpErrorKind::Cancelled);
    }
}

#[test]
fn dropping_the_session_leaves_running_requests_alone() {
    let server = Server::plain(|_, stream| {
        send_raw(stream, b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nabc")?;
        std::thread::sleep(Duration::from_millis(200));
        send_raw(stream, b"def")?;
        Ok(true)
    });
    let session = Session::new().expect("session");
    let cancel = Cancel::new();
    let mut response = session
        .send(&request(server.port, "/"), &cancel, &mut |_| {})
        .expect("head");
    drop(session);
    assert_eq!(body(&mut response).expect("body"), b"abcdef");
    drop(response);
    assert_contexts_freed(&cancel);
}

#[test]
fn dropping_a_response_half_read_frees_it() {
    let servers = servers();
    let session = Session::new().expect("session");
    let cancel = Cancel::new();
    for _ in 0..50 {
        let request = request(servers.web.port, "/half");
        let mut response = session.send(&request, &cancel, &mut |_| {}).expect("head");
        response.chunk().expect("first");
    }
    drop(session);
    assert_contexts_freed(&cancel);
}
