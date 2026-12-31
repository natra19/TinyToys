//! Bodies on their way out: slow, stalled, answered early and shared.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use super::server::{Server, content_length, deaf, ok, send_raw};
use super::*;

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn post(port: u16, body: Vec<BodyPart>) -> Request {
    let mut request = request(port, "/");
    request.method = "POST".to_owned();
    request.body = body;
    request
}

#[test]
fn an_upload_that_moves_outlasts_the_timeout_and_the_wait_counts_anew() {
    const SIZE: usize = 32 * 1024 * 1024;
    // About 5 MiB a second, so over six seconds in all, then a pause before the answer.
    let server = Server::plain(|head, stream| {
        let mut left = content_length(head);
        let mut buffer = vec![0; 256 * 1024];
        while left > 0 {
            let len = buffer.len().min(left as usize);
            stream.read_exact(&mut buffer[..len])?;
            left -= len as u64;
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(800));
        ok(stream, b"all")
    });
    let mut upload = post(server.port, vec![BodyPart::Bytes(pattern(SIZE))]);
    upload.timeout = Duration::from_secs(3);
    let started = Instant::now();
    let mut response = send(&Session::new().expect("session"), &upload).expect("sent");
    assert!(started.elapsed() > upload.timeout, "too fast to prove it");
    assert_eq!(body(&mut response).expect("body"), b"all");
}

#[test]
fn an_upload_that_stops_times_out() {
    let server = deaf();
    let mut upload = post(
        server.port,
        vec![BodyPart::Bytes(vec![0; 64 * 1024 * 1024])],
    );
    upload.timeout = Duration::from_secs(1);
    let session = Session::new().expect("session");
    assert_eq!(kind(send(&session, &upload)), HttpErrorKind::TimedOut);
}

/// The answer of a server that keeps taking the body arrives.
#[test]
fn an_early_answer_from_a_server_that_reads_on_is_returned() {
    let server = Server::plain(|head, stream| {
        send_raw(
            stream,
            b"HTTP/1.1 413 Too Large\r\nContent-Length: 3\r\n\r\nbig",
        )?;
        super::server::read_body(head, stream)?;
        Ok(false)
    });
    let upload = post(
        server.port,
        vec![BodyPart::Bytes(pattern(16 * 1024 * 1024))],
    );
    let session = Session::new().expect("session");
    let mut response = send(&session, &upload).expect("the answer");
    assert_eq!(response.head().status, 413);
    assert_eq!(body(&mut response).expect("body"), b"big");
}

/// A server that answers and closes with the body unread resets the connection, and Windows
/// drops the answer with it (also seen with `RST_STREAM` over HTTP/2). The request then ends
/// as a lost connection; either way it is sent only once.
#[test]
fn an_early_answer_and_a_close_is_not_sent_again() {
    let server = Server::plain(|_, stream| {
        send_raw(
            stream,
            b"HTTP/1.1 413 Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        Ok(false)
    });
    let upload = post(
        server.port,
        vec![BodyPart::Bytes(vec![0; 32 * 1024 * 1024])],
    );
    match send(&Session::new().expect("session"), &upload) {
        Ok(response) => assert_eq!(response.head().status, 413),
        Err(error) => assert_eq!(error.kind, HttpErrorKind::ConnectionLost, "{error}"),
    }
    assert_eq!((server.connections(), server.heads().len()), (1, 1));
}

#[test]
fn one_request_sent_twice_at_once_sends_the_right_bytes_both_times() {
    const SIZE: usize = 8 * 1024 * 1024;
    let server = Server::plain(|head, stream| {
        let body = super::server::read_body(head, stream)?;
        if body != pattern(SIZE) {
            return Err(io::Error::other("mixed up"));
        }
        ok(stream, b"right")
    });
    let mut file = tempfile::NamedTempFile::new().expect("file");
    file.write_all(&pattern(SIZE)).expect("write");
    let upload = post(
        server.port,
        vec![BodyPart::File(file.reopen().expect("reopen"))],
    );
    let session = Session::new().expect("session");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..3 {
                    let mut response = send(&session, &upload).expect("sent");
                    assert_eq!(body(&mut response).expect("body"), b"right");
                }
            });
        }
    });
}
