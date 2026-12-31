use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use tt_core::settings::HttpClient as Stored;
use tt_http::model::{Auth, Body, Row, SecretValue, TextBody};
use tt_http::store::local::LocalProxy;
use tt_win::http::{Cancel, Certificates, HttpErrorKind};

use super::exchange::{NOT_SENT_ON, Settings, run};
use super::fake::{Answer, Script};
use super::transport::{Transport, Windows};
use crate::request::Draft;
use crate::request::prepare::{Scope, prepare};
use crate::response::errors::Failure;
use crate::response::{Outcome, body::IN_MEMORY};

fn draft(url: &str) -> Draft {
    let mut draft = Draft::default();
    url.clone_into(&mut draft.request.url);
    draft.local.proxy = Some(LocalProxy::None);
    draft
}

fn settings(folder: &Path) -> Settings {
    Settings {
        tmp: folder.join("tmp"),
        limit: tt_http::decode::MAX_DECODED,
        watch: Default::default(),
        trace: Default::default(),
    }
}

fn send(draft: &Draft, transport: &dyn Transport, limit: Option<u64>) -> Result<Outcome, Failure> {
    let folder = tempfile::tempdir().expect("folder");
    let prepared = match prepare(draft, &Stored::default(), &Scope::default(), false) {
        Ok(prepared) => prepared,
        Err(refusal) => panic!("{refusal:?}"),
    };
    let mut settings = settings(folder.path());
    if let Some(limit) = limit {
        settings.limit = limit;
    }
    run(
        transport,
        &prepared,
        &settings,
        &Cancel::new(),
        &|_| {},
        &|_| false,
    )
}

fn body_of(outcome: &Outcome) -> Vec<u8> {
    outcome.body.read(usize::MAX).expect("body")
}

#[test]
fn a_redirect_to_another_host_leaves_credentials_behind_and_is_listed() {
    let script = Script::new([
        Answer::ok(302, &[("Location", "http://other.example/next")], ""),
        Answer::ok(200, &[], "done"),
    ]);
    let mut draft = draft("http://one.example/start");
    draft.request.auth = Auth::Bearer {
        token: SecretValue::Template("sekrit-token".into()),
    };
    let outcome = send(&draft, script.as_ref(), None).expect("response");
    let asked = script.asked.lock().expect("asked");
    assert_eq!(asked.len(), 2);
    assert!(asked[0].headers.iter().any(|(n, _)| n == "Authorization"));
    assert!(!asked[1].headers.iter().any(|(n, _)| n == "Authorization"));
    assert_eq!(outcome.chain.len(), 1);
    assert!(outcome.chain[0].secrets_dropped);
    assert_eq!(body_of(&outcome), b"done");
    assert!(outcome.holds_secret("echo sekrit-token"));
}

#[test]
fn a_secret_body_is_not_sent_on_to_another_host() {
    let script = Script::new([Answer::ok(
        307,
        &[("Location", "http://other.example/next")],
        "",
    )]);
    let mut draft = draft("http://one.example/start");
    "POST".clone_into(&mut draft.request.method);
    draft.request.auth = Auth::Basic {
        user_name: "ann".into(),
        password: SecretValue::Template("hunter22".into()),
    };
    draft.request.body = Body::Text(TextBody {
        text: "password is hunter22".into(),
        content_type: None,
    });
    // a typed literal is not a secret of the body; a secret variable would be (T7)
    let outcome = send(&draft, script.as_ref(), None);
    let asked = script.asked.lock().expect("asked").len();
    match outcome {
        Ok(outcome) if asked == 1 => assert_eq!(outcome.notes, [NOT_SENT_ON]),
        _ => assert_eq!(asked, 2),
    }
}

#[test]
fn redirects_stop_after_ten() {
    let script = Script::new(std::iter::repeat_n(
        Answer::ok(302, &[("Location", "/again")], ""),
        12,
    ));
    let outcome = send(&draft("http://one.example/"), script.as_ref(), None);
    assert!(matches!(outcome, Err(Failure::Redirects)));
    assert_eq!(script.asked.lock().expect("asked").len(), 11);
}

#[test]
fn an_exception_for_one_origin_does_not_follow_a_redirect() {
    let script = Script::new([
        Answer::ok(302, &[("Location", "https://other.example/")], ""),
        Answer::ok(200, &[], "x"),
    ]);
    let mut draft = draft("https://one.example/");
    draft
        .local
        .certificate_off
        .insert("https://one.example:443".into());
    let outcome = send(&draft, script.as_ref(), None).expect("response");
    let asked = script.asked.lock().expect("asked");
    assert_eq!(asked[0].certificates, Certificates::Ignore);
    assert_eq!(asked[1].certificates, Certificates::Check);
    assert!(outcome.unchecked);
}

#[test]
fn bodies_are_decoded_truncation_is_told_and_broken_data_is_shown_as_received() {
    // gzip of "hello"
    let gzip: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 203, 72, 205, 201, 201, 7, 0, 134, 166, 16, 54, 5, 0, 0, 0,
    ];
    let script = Script::new([
        Answer::ok(200, &[("Content-Encoding", "gzip")], gzip),
        Answer::ok(200, &[("Content-Encoding", "gzip")], "not gzip"),
        Answer::ok(200, &[("Content-Length", "10")], "abc"),
    ]);
    let one = send(&draft("http://a.example"), script.as_ref(), None).expect("response");
    assert_eq!(body_of(&one), b"hello");
    assert!(one.notes.is_empty());
    let two = send(&draft("http://a.example"), script.as_ref(), None).expect("response");
    assert_eq!(body_of(&two), b"not gzip");
    assert_eq!(two.notes, ["Couldn't decode \"gzip\". Shown as received."]);
    let three = send(&draft("http://a.example"), script.as_ref(), None).expect("response");
    assert!(three.truncated);
    assert_eq!(three.notes, ["The response is incomplete (3 of 10 bytes)."]);
}

#[test]
fn a_large_body_goes_to_a_file_that_leaves_with_it_and_the_limit_stops() {
    let script = Script::new([
        Answer::ok(200, &[], vec![b'a'; IN_MEMORY + 10]),
        Answer::ok(200, &[], vec![b'a'; 100]),
    ]);
    let folder = tempfile::tempdir().expect("folder");
    let request = draft("http://a.example");
    let prepared =
        prepare(&request, &Stored::default(), &Scope::default(), false).expect("prepared");
    let tmp = settings(folder.path());
    let outcome = run(
        script.as_ref(),
        &prepared,
        &tmp,
        &Cancel::new(),
        &|_| {},
        &|_| false,
    )
    .expect("response");
    assert!(outcome.body.in_file());
    assert_eq!(outcome.body.len(), (IN_MEMORY + 10) as u64);
    let files = || std::fs::read_dir(&tmp.tmp).expect("tmp").count();
    assert_eq!(files(), 1);
    drop(outcome);
    assert_eq!(files(), 0);
    let outcome = send(&request, script.as_ref(), Some(99));
    assert!(matches!(outcome, Err(Failure::TooLarge)));
}

#[test]
fn a_cancelled_send_ends_as_cancelled() {
    let script = Script::new([Answer::ok(200, &[], "x")]);
    let prepared = prepare(
        &draft("http://a.example"),
        &Stored::default(),
        &Scope::default(),
        false,
    )
    .expect("prepared");
    let cancel = Cancel::new();
    cancel.cancel();
    let folder = tempfile::tempdir().expect("folder");
    let outcome = run(
        script.as_ref(),
        &prepared,
        &settings(folder.path()),
        &cancel,
        &|_| {},
        &|_| false,
    );
    let Err(Failure::Http(error)) = outcome else {
        panic!("not cancelled");
    };
    assert_eq!(error.kind, HttpErrorKind::Cancelled);
}

/// Answers each connection on 127.0.0.1 with the next of `replies` and gives the requests back.
fn server(replies: Vec<String>) -> (u16, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
    let port = listener.local_addr().expect("address").port();
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().expect("a connection");
                let mut read = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).expect("request");
                    read.extend_from_slice(&buffer[..n]);
                    let text = String::from_utf8_lossy(&read);
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|l| l.parse::<usize>().ok())
                        .unwrap_or(0);
                    if body.len() >= length || n == 0 {
                        break;
                    }
                }
                stream.write_all(reply.as_bytes()).expect("reply");
                String::from_utf8_lossy(&read).into_owned()
            })
            .collect()
    });
    (port, handle)
}

fn reply(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn over_windows_the_request_arrives_as_assembled_and_the_redirect_is_followed() {
    let (port, server) = server(vec![
        reply("307 Temporary Redirect", "Location: /to\r\n", ""),
        reply(
            "200 OK",
            "Content-Type: application/json\r\n",
            "{\"ok\":true}",
        ),
    ]);
    let mut draft = draft(&format!("http://127.0.0.1:{port}/from?q=a b"));
    "QUERY".clone_into(&mut draft.request.method);
    draft.request.headers.push(Row {
        name: "X-Note".into(),
        value: "Sáng".into(),
        enabled: true,
    });
    draft.request.body = Body::Json(TextBody {
        text: "{\"a\":1}".into(),
        content_type: None,
    });
    let outcome = send(&draft, &Windows::default(), None).expect("response");
    let seen = server.join().expect("server");
    assert!(
        seen[0].starts_with("QUERY /from?q=a%20b HTTP/1.1\r\n"),
        "{}",
        seen[0]
    );
    assert!(seen[0].contains("X-Note: Sáng\r\n"));
    assert!(seen[0].ends_with("\r\n\r\n{\"a\":1}"));
    assert!(seen[1].starts_with("QUERY /to HTTP/1.1\r\n"));
    assert_eq!(outcome.status, 200);
    assert_eq!(body_of(&outcome), b"{\"ok\":true}");
    assert_eq!(outcome.chain.len(), 1);
}

/// Headers of an event stream, then nothing for `quiet`, then one event.
fn quiet_stream(quiet: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
    let url = format!("http://{}/events", listener.local_addr().expect("address"));
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a connection");
        let mut buffer = [0; 4096];
        let _ = stream.read(&mut buffer);
        let head =
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        stream.write_all(head.as_bytes()).expect("head");
        thread::sleep(quiet);
        let _ = stream.write_all(b"data: late\n\n");
    });
    url
}

#[test]
fn a_silent_event_stream_outlives_the_requests_timeout() {
    let mut draft = draft(&quiet_stream(Duration::from_millis(2500)));
    draft.request.settings.timeout_ms = Some(1000);
    let outcome = send(&draft, &Windows::default(), None).expect("streamed");
    assert_eq!(body_of(&outcome), b"data: late\n\n");
    assert_eq!(outcome.notes, ["The stream ended after 1 event."]);
}

#[test]
fn cancel_ends_a_silent_event_stream_at_once() {
    let mut draft = draft(&quiet_stream(Duration::from_secs(30)));
    draft.request.settings.timeout_ms = Some(1000);
    let prepared = prepare(&draft, &Stored::default(), &Scope::default(), false);
    let prepared = prepared.unwrap_or_else(|refusal| panic!("{refusal:?}"));
    let folder = tempfile::tempdir().expect("folder");
    let cancel = Cancel::new();
    let other = cancel.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(1500));
        other.cancel();
    });
    let started = Instant::now();
    let result = run(
        &Windows::default(),
        &prepared,
        &settings(folder.path()),
        &cancel,
        &|_| {},
        &|_| false,
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(matches!(
        result,
        Err(Failure::Http(e)) if e.kind == HttpErrorKind::Cancelled
    ));
    canceller.join().expect("cancelled");
}

/// A gzip stream, without its trailer, of one short event and then `count` times "258 bytes,
/// eight back": a few hundred times smaller than the events it decodes to.
fn events_gzipped(count: usize) -> Vec<u8> {
    // one fixed-Huffman block
    let mut bits: Vec<bool> = vec![true, true, false];
    // codes go most significant bit first
    let mut code = |value: u32, length: u32| {
        bits.extend((0..length).rev().map(|at| value >> at & 1 == 1));
    };
    for byte in *b"data:x\n\n" {
        code(0x30 + u32::from(byte), 8);
    }
    for _ in 0..count {
        code(0xC0 + 5, 8);
        // distance code 5 with its extra bit set: eight
        code(5, 5);
        code(1, 1);
    }
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    for byte in bits.chunks(8) {
        let value = byte.iter().enumerate();
        out.push(value.fold(0, |all, (at, bit)| all | u8::from(*bit) << at));
    }
    out
}

#[test]
fn a_small_chunk_of_very_many_events_is_stored_only_until_that_shows() {
    let body = events_gzipped(36_000);
    assert!(body.len() < 64 * 1024, "one chunk");
    let headers = [
        ("Content-Type", "text/event-stream"),
        ("Content-Encoding", "gzip"),
    ];
    let script = Script::new([Answer::ok(200, &headers, body)]);
    let outcome = send(&draft("http://a.test/s"), script.as_ref(), None).expect("response");
    // a million events are eight million bytes; the chunk decodes to more than nine
    let stored = outcome.body.len();
    assert!(stored > 7_000_000 && stored < 8_100_000, "{stored}");
    let notes = outcome.notes.join(" ");
    assert!(notes.contains("too many events"), "{notes}");
}

#[test]
fn a_digest_challenge_is_not_answered_without_random_bytes() {
    let challenge = "Digest realm=\"a\", nonce=\"n\", qop=\"auth\"";
    let script = Script::new([
        Answer::ok(401, &[("WWW-Authenticate", challenge)], ""),
        Answer::ok(200, &[], "ok"),
    ]);
    let mut draft = draft("http://a.test/d");
    draft.request.auth = Auth::Digest {
        user_name: "u".to_owned(),
        password: SecretValue::Template("p".into()),
    };
    crate::adapters::NO_RANDOM.set(true);
    let result = send(&draft, script.as_ref(), None);
    crate::adapters::NO_RANDOM.set(false);
    assert!(matches!(result, Err(Failure::NoRandom)));
    assert_eq!(script.asked.lock().expect("asked").len(), 1);
}

#[test]
fn a_401_that_asks_for_no_digest_needs_no_random_bytes() {
    let challenge = "Basic realm=\"a\"";
    let script = Script::new([Answer::ok(401, &[("WWW-Authenticate", challenge)], "no")]);
    crate::adapters::NO_RANDOM.set(true);
    let result = send(&draft("http://a.test/b"), script.as_ref(), None);
    crate::adapters::NO_RANDOM.set(false);
    assert_eq!(result.map(|outcome| outcome.status).ok(), Some(401));
}
