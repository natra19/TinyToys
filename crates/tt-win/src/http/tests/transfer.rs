//! Large bodies, back-pressure and memory.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::GetCurrentProcess;

use super::server::{Server, content_length};
use super::*;

const BLOCK: usize = 64 * 1024;

fn byte_at(position: u64) -> u8 {
    (position % 251) as u8
}

fn block(from: u64) -> Vec<u8> {
    (from..from + BLOCK as u64).map(byte_at).collect()
}

/// `GET` answers `size` bytes; `POST` checks the bytes it gets and answers how many.
fn bulk(size: u64, written: Arc<AtomicU64>) -> Server {
    Server::plain(move |head, stream| {
        if head.starts_with(b"POST") {
            let mut buffer = vec![0; BLOCK];
            let (mut seen, length) = (0u64, content_length(head));
            while seen < length {
                let read = stream.read(&mut buffer)?;
                let right = buffer[..read]
                    .iter()
                    .enumerate()
                    .all(|(i, &b)| b == byte_at(seen + i as u64));
                if read == 0 || !right {
                    return Err(io::Error::other("wrong upload"));
                }
                seen += read as u64;
            }
            return super::server::ok(stream, seen.to_string().as_bytes());
        }
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n")?;
        let mut sent = 0;
        while sent < size {
            let part = block(sent);
            let len = part.len().min((size - sent) as usize);
            stream.write_all(&part[..len])?;
            sent += len as u64;
            written.store(sent, Ordering::SeqCst);
        }
        Ok(true)
    })
}

fn download(server: &Server, size: u64, mut each: impl FnMut()) {
    let session = Session::new().expect("session");
    let mut response = send(&session, &request(server.port, "/")).expect("head");
    let mut seen = 0u64;
    while let Some(chunk) = response.chunk().expect("chunk") {
        let right = chunk
            .iter()
            .enumerate()
            .all(|(i, &b)| b == byte_at(seen + i as u64));
        assert!(right, "wrong bytes near {seen}");
        seen += chunk.len() as u64;
        each();
    }
    assert_eq!((seen, response.received()), (size, size));
}

/// Half from a file and half from memory.
fn upload(server: &Server, size: u64, each: impl FnMut()) {
    let half = size / 2;
    let mut file = tempfile::NamedTempFile::new().expect("file");
    for from in (0..half).step_by(BLOCK) {
        let part = block(from);
        file.write_all(&part[..BLOCK.min((half - from) as usize)])
            .expect("write");
    }
    let memory: Vec<u8> = (half..size).map(byte_at).collect();
    let mut post = request(server.port, "/");
    post.method = "POST".to_owned();
    post.body = vec![
        BodyPart::File(file.reopen().expect("reopen")),
        BodyPart::Bytes(memory),
    ];
    let session = Session::new().expect("session");
    let mut each = each;
    let mut response = session
        .send(&post, &Cancel::new(), &mut |_| each())
        .expect("sent");
    assert_eq!(
        body(&mut response).expect("answer"),
        size.to_string().into_bytes()
    );
}

#[test]
fn streams_large_bodies_both_ways() {
    let size = 24 * 1024 * 1024 + 123;
    let server = bulk(size, Arc::default());
    download(&server, size, || {});
    upload(&server, size, || {});
}

#[test]
fn a_reader_that_stops_reading_stops_the_server() {
    let size = 512 * 1024 * 1024;
    let written = Arc::new(AtomicU64::new(0));
    let server = bulk(size, Arc::clone(&written));
    let session = Session::new().expect("session");
    let mut response = send(&session, &request(server.port, "/")).expect("head");
    assert!(response.chunk().expect("first").is_some());
    std::thread::sleep(Duration::from_secs(1));
    let buffered = written.load(Ordering::SeqCst);
    println!("server wrote {buffered} bytes while one chunk was read");
    assert!(buffered < 64 * 1024 * 1024, "{buffered}");
}

fn private_bytes() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the pseudo handle of this process and a struct of the passed size.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size_of_val(&counters) as u32,
        )
    };
    assert!(ok.as_bool());
    counters.PrivateUsage
}

#[test]
#[ignore = "measures the whole process: run alone"]
fn half_a_gigabyte_each_way_does_not_grow_memory() {
    let size = 500 * 1024 * 1024;
    let server = bulk(size, Arc::default());
    let before = private_bytes();
    let mut peak = before;
    download(&server, size, || peak = peak.max(private_bytes()));
    println!("download: private bytes grew by {}", peak - before);
    assert!(peak - before < 32 * 1024 * 1024);
    // The upload's memory half is the caller's own, so it is left out: file only.
    let mut file = tempfile::NamedTempFile::new().expect("file");
    for from in (0..size).step_by(BLOCK) {
        file.write_all(&block(from)).expect("write");
    }
    let mut post = request(server.port, "/");
    post.method = "POST".to_owned();
    post.timeout = Duration::from_secs(300);
    post.body = vec![BodyPart::File(file.reopen().expect("reopen"))];
    let before = private_bytes();
    let session = Session::new().expect("session");
    let cancel = Cancel::new();
    let sending = std::thread::spawn(move || {
        let mut response = session.send(&post, &cancel, &mut |_| {}).expect("sent");
        body(&mut response).expect("answer")
    });
    let mut peak = before;
    while !sending.is_finished() {
        peak = peak.max(private_bytes());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        sending.join().expect("upload"),
        size.to_string().into_bytes()
    );
    println!("upload: private bytes grew by {}", peak - before);
    assert!(peak - before < 32 * 1024 * 1024);
}
