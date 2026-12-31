//! The failures that can be caused on this machine alone.

use std::fs::File;
use std::io::Write;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use super::server::{Server, ok, send_raw, stall};
use super::*;

fn session() -> Session {
    Session::new().expect("session")
}

#[test]
fn closed_port_and_bad_name() {
    let free = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = free.local_addr().expect("address").port();
    drop(free);
    assert_eq!(
        kind(send(&session(), &request(port, "/"))),
        HttpErrorKind::CannotConnect
    );
    let mut request = request(80, "/");
    // Not a name a server could be asked for.
    request.host = "-.".to_owned();
    assert_eq!(
        kind(send(&session(), &request)),
        HttpErrorKind::NameNotResolved
    );
}

#[test]
fn broken_answers() {
    let server = Server::plain(|head, stream| {
        if head.starts_with(b"GET /garbage") {
            send_raw(stream, b"this is not HTTP\r\n\r\n")?;
        } else if head.starts_with(b"GET /huge") {
            stream.write_all(b"HTTP/1.1 200 OK\r\n")?;
            for n in 0..2000 {
                write!(stream, "X-{n}: {}\r\n", "v".repeat(100))?;
            }
            send_raw(stream, b"Content-Length: 0\r\n\r\n")?;
        }
        Ok(false)
    });
    let fails = |target: &str| send(&session(), &request(server.port, target)).err();
    let silent = fails("/silent").expect("no answer");
    assert!(
        matches!(
            silent.kind,
            HttpErrorKind::ConnectionLost | HttpErrorKind::InvalidResponse
        ),
        "{silent}"
    );
    assert_eq!(
        fails("/garbage").map(|e| e.kind),
        Some(HttpErrorKind::InvalidResponse)
    );
    assert_eq!(
        fails("/huge").map(|e| e.kind),
        Some(HttpErrorKind::HeadersTooLarge)
    );
}

#[test]
fn a_response_without_headers_has_none() {
    let server = Server::plain(|_, stream| {
        send_raw(stream, b"HTTP/1.1 200 OK\r\n\r\nrest")?;
        Ok(false)
    });
    let mut response = send(&session(), &request(server.port, "/")).expect("head");
    assert!(response.head().headers.is_empty());
    assert_eq!(body(&mut response).expect("body"), b"rest");
}

#[test]
fn a_short_body_is_left_to_the_caller_to_notice() {
    let server = Server::plain(|head, stream| {
        if head.starts_with(b"GET /chunked") {
            send_raw(
                stream,
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\nshort",
            )?;
        } else {
            send_raw(
                stream,
                b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\nshort",
            )?;
        }
        Ok(false)
    });
    let mut response = send(&session(), &request(server.port, "/")).expect("head");
    assert_eq!(body(&mut response).expect("no error"), b"short");
    assert_eq!(response.received(), 5);
    assert_eq!(response.head().header("content-length"), Some(&b"1000"[..]));

    let mut response = send(&session(), &request(server.port, "/chunked")).expect("head");
    let first = body(&mut response).expect_err("cut chunk");
    assert_eq!(response.chunk().expect_err("stays failed"), first);
}

// The limits below are what is under test; everything a loaded machine could delay is given
// far longer.
#[test]
fn times_out_before_the_headers_and_between_chunks() {
    let server = Server::plain(|head, stream| {
        if head.starts_with(b"GET /body") {
            send_raw(
                stream,
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf.",
            )?;
        }
        stall(stream)
    });
    let mut slow = request(server.port, "/head");
    slow.timeout = Duration::from_millis(400);
    let started = Instant::now();
    assert_eq!(kind(send(&session(), &slow)), HttpErrorKind::TimedOut);
    assert!(started.elapsed() >= slow.timeout);
    assert!(started.elapsed() < Duration::from_secs(15));

    // The silence limit starts as the request's timeout.
    slow.target = "/body".to_owned();
    slow.timeout = Duration::from_secs(5);
    let mut response = send(&session(), &slow).expect("head");
    assert_eq!(response.chunk().expect("first"), Some(&b"half."[..]));
    let waited = Instant::now();
    let stalled = response.chunk().expect_err("silence");
    assert_eq!(stalled.kind, HttpErrorKind::TimedOut);
    assert!(waited.elapsed() >= slow.timeout);
}

#[test]
fn waits_without_limit_once_told_to() {
    let server = Server::plain(|_, stream| {
        send_raw(stream, b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\na")?;
        std::thread::sleep(Duration::from_secs(4));
        send_raw(stream, b"b")?;
        Ok(true)
    });
    let mut slow = request(server.port, "/");
    slow.timeout = Duration::from_secs(3);
    let mut response = send(&session(), &slow).expect("head");
    response.set_silence_limit(None);
    assert_eq!(body(&mut response).expect("both"), b"ab");
}

#[test]
fn a_body_file_that_shrinks_ends_the_request() {
    let server = Server::plain(|_, stream| ok(stream, b""));
    let mut file = tempfile::NamedTempFile::new().expect("file");
    file.write_all(&[7; 200_000]).expect("write");
    let other = file.reopen().expect("reopen");
    let mut upload = request(server.port, "/");
    upload.method = "POST".to_owned();
    upload.body = vec![BodyPart::File(File::open(file.path()).expect("open"))];
    let result = session().send(&upload, &Cancel::new(), &mut |_| {
        other.set_len(10).expect("shrink");
    });
    assert_eq!(kind(result), HttpErrorKind::BodyFile);
}
