//! A server on the loopback address that answers as told.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answer {
    #[default]
    Good,
    /// One byte differs.
    Altered,
    /// The connection closes half way.
    Cut,
    Longer,
    Redirect,
    Forbidden,
    /// The whole file whatever range was asked.
    WithoutRange,
    /// The headers, then silence.
    Stall,
}

pub struct Server {
    pub port: u16,
    answer: Arc<Mutex<Answer>>,
}

impl Server {
    /// Serves `files` by their path until the test process ends.
    pub fn start(files: HashMap<String, Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let answer = Arc::new(Mutex::new(Answer::Good));
        let shared = Arc::clone(&answer);
        let files = Arc::new(files);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (files, answer) = (Arc::clone(&files), Arc::clone(&shared));
                std::thread::spawn(move || {
                    let answer = *answer.lock().unwrap_or_else(PoisonError::into_inner);
                    serve(stream, &files, answer);
                });
            }
        });
        Self { port, answer }
    }

    pub fn answer(&self, answer: Answer) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    }
}

/// One request per connection.
fn serve(mut stream: TcpStream, files: &HashMap<String, Vec<u8>>, answer: Answer) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let (mut path, mut range) = (String::new(), None);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(rest) = line.strip_prefix("GET ") {
            path = rest.split(' ').next().unwrap_or_default().to_owned();
        }
        if let Some(rest) = line.strip_prefix("Range: bytes=") {
            let (first, last) = rest.trim().split_once('-').expect("range");
            let bound = |text: &str| text.parse::<usize>().expect("number");
            range = Some((bound(first), bound(last)));
        }
    }
    let Some(whole) = files.get(&path) else {
        let _ = stream.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let range = range.filter(|_| answer != Answer::WithoutRange);
    let (status, mut body, extra) = match range {
        Some((first, last)) => (
            "206 Partial Content",
            whole[first..=last].to_vec(),
            format!("Content-Range: bytes {first}-{last}/{}\r\n", whole.len()),
        ),
        None => ("200 OK", whole.clone(), String::new()),
    };
    let (status, extra) = match answer {
        Answer::Redirect => ("302 Found", "Location: /elsewhere\r\n".to_owned()),
        Answer::Forbidden => ("403 Forbidden", extra),
        _ => (status, extra),
    };
    match answer {
        Answer::Altered => body[0] ^= 1,
        Answer::Longer => body.push(0),
        _ => {}
    }
    let head = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    match answer {
        Answer::Cut => {
            let _ = stream.write_all(&body[..body.len() / 2]);
        }
        Answer::Stall => std::thread::sleep(Duration::from_secs(30)),
        _ => {
            let _ = stream.write_all(&body);
        }
    }
}
