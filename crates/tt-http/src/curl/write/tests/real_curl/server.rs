//! A server on 127.0.0.1 that keeps the requests it gets.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub(super) struct Received {
    pub method: String,
    pub path: String,
    headers: Vec<(String, Vec<u8>)>,
    pub body: Vec<u8>,
}

pub(super) struct ReceivedPart {
    pub name: Vec<u8>,
    pub content: Vec<u8>,
    pub content_type: Option<Vec<u8>>,
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|w| w == wanted)
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
    }

    /// The parts of a multipart body.
    pub fn parts(&self) -> Vec<ReceivedPart> {
        let kind = String::from_utf8_lossy(self.header("Content-Type").unwrap_or_default());
        let boundary = format!("\r\n--{}", kind.rsplit("boundary=").next().unwrap_or(""));
        let mut rest = [b"\r\n".as_slice(), &self.body].concat();
        let mut parts = Vec::new();
        while let Some(at) = find(&rest, boundary.as_bytes()) {
            let piece = rest[..at].to_vec();
            rest = rest.split_off(at + boundary.len());
            let Some(head_end) = find(&piece, b"\r\n\r\n") else {
                continue;
            };
            let head = &piece[..head_end];
            let name_at = find(head, b"name=\"").map_or(0, |at| at + 6);
            let name_end = find(&head[name_at..], b"\"").map_or(head.len(), |at| name_at + at);
            let content_type = find(head, b"Content-Type: ").map(|at| head[at + 14..].to_vec());
            parts.push(ReceivedPart {
                name: head[name_at..name_end].to_vec(),
                content: piece[head_end + 4..].to_vec(),
                content_type,
            });
        }
        parts
    }
}

pub(super) struct Server {
    pub port: u16,
    received: Receiver<Received>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (send, received) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &send);
            }
        });
        Self { port, received }
    }

    /// The request of the last command; the shell has ended, so it is here or never comes.
    pub fn take(&self) -> Option<Received> {
        self.received.recv_timeout(Duration::from_millis(500)).ok()
    }
}

fn serve(stream: TcpStream, send: &Sender<Received>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    let mut head = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            return;
        }
        if line == b"\r\n" {
            break;
        }
        head.push(line.strip_suffix(b"\r\n").unwrap_or(&line).to_vec());
    }
    let first = String::from_utf8_lossy(head.first().map_or(&[][..], Vec::as_slice)).into_owned();
    let mut words = first.split(' ');
    let method = words.next().unwrap_or("").to_owned();
    let path = words.next().unwrap_or("").to_owned();
    let headers: Vec<(String, Vec<u8>)> = head
        .iter()
        .skip(1)
        .filter_map(|line| {
            let at = find(line, b":")?;
            let name = String::from_utf8_lossy(&line[..at]).into_owned();
            Some((name, line[at + 1..].trim_ascii().to_vec()))
        })
        .collect();
    let mut request = Received {
        method,
        path,
        headers,
        body: Vec::new(),
    };
    if request.header("Expect").is_some() {
        let _ = reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let length = request
        .header("Content-Length")
        .and_then(|v| std::str::from_utf8(v).ok()?.parse().ok())
        .unwrap_or(0);
    request.body = vec![0; length];
    if reader.read_exact(&mut request.body).is_err() {
        return;
    }
    let _ = reader
        .get_mut()
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = send.send(request);
}
