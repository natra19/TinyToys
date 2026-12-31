//! The received target against `Url::target()`, through the real transport on loopback.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};

use tt_win::http::{Cancel, Proxy, Request, Session};

use super::*;

/// Answers every request on 127.0.0.1 and reports its target.
fn server() -> (u16, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let (targets, received) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let targets = targets.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    let target = line.split(' ').nth(1).unwrap_or_default().to_owned();
                    while line != "\r\n" {
                        line.clear();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                    }
                    line.clear();
                    let _ = targets.send(target);
                    let reply = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
                    if reader.get_mut().write_all(reply).is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, received)
}

const AWKWARD: &[&str] = &[
    "",
    "?q",
    "/a/../b",
    "/a/./b",
    "/a\\b",
    "/a\\..\\b",
    "/..\\a",
    "/a/..\\b",
    "/../a/../b",
    "/./a",
    "//x/..",
    "/a/b/c/./../../g",
    "/a/%2e%2e/b",
    "/a/.%2E/b",
    "/a/%2e/b",
    "/%2e%2e/..",
    "/a/..%2fb",
    "/a%5c..%5cb",
    "/a;p/../b",
    "/:/../x",
    "/c:/../x",
    "/c|/../x",
    "/a?q=../x\\y/./z",
    "/a/..?x=/./",
    "/..?",
    "/?\\..\\",
    "/a?/../b",
    "/%zz/../a",
    "/a b/../é/\"<>{}|^`/..",
    "/a/ ../b",
    "/a/.. /b",
    "/a/..;/b",
    "/a/*/../b",
    "/a//b/.//c",
    "/a/b/../../../..",
    "/a/x#/../y",
    "/a'()!$&+,=@[]/../~",
];

/// Every path of up to four segments made of these.
fn combinations() -> Vec<String> {
    const SEGMENTS: [&str; 9] = ["", "a", ".", "..", "...", "%2e", "b\\..", ".a", "c:"];
    let mut all = vec![String::new()];
    let mut longest = vec![String::new()];
    for _ in 0..4 {
        longest = longest
            .iter()
            .flat_map(|path| SEGMENTS.iter().map(move |s| format!("{path}/{s}")))
            .collect();
        all.extend_from_slice(&longest);
    }
    all
}

#[test]
fn the_server_receives_exactly_the_target_of_the_url() {
    let (port, received) = server();
    let session = Session::new().expect("session");
    let paths = AWKWARD.iter().map(|p| (*p).to_owned());
    let mut wrong = Vec::new();
    for path in paths.chain(combinations()) {
        let typed = Marked::plain(format!("http://127.0.0.1:{port}{path}"));
        let target = Url::parse(&typed).expect("url").target();
        let mut request = Request::new(false, "127.0.0.1", port);
        request.target = target.expose().to_owned();
        request.proxy = Proxy::None;
        session
            .send(&request, &Cancel::new(), &mut |_| {})
            .expect("sent");
        let got = received.recv().expect("a request");
        if got != target.expose() {
            wrong.push((path, target.expose().to_owned(), got));
        }
    }
    let first: Vec<_> = wrong.iter().take(20).collect();
    assert!(
        wrong.is_empty(),
        "{} differ, such as {first:?}",
        wrong.len()
    );
}

#[test]
fn rewrites_paths_as_windows_does() {
    let target = |path: &str| {
        let typed = Marked::plain(format!("http://h{path}"));
        Url::parse(&typed)
            .expect("url")
            .target()
            .expose()
            .to_owned()
    };
    for (typed, sent) in [
        ("/a/../b", "/b"),
        ("/a\\.\\b", "/a/b"),
        ("/a/b/..", "/a/"),
        ("//a/..", "//"),
        ("/a/..//b", "//b"),
        ("/../a/./b", "/../a/./b"),
        ("/..\\a", "/../a"),
        ("/a/%2e%2e/b", "/a/%2e%2e/b"),
        ("/a/.?q=\\..", "/a/?q=\\.."),
    ] {
        assert_eq!(target(typed), sent, "{typed}");
    }
}

#[test]
fn a_secret_stays_marked_through_the_rewriting() {
    let mut typed = Marked::plain("http://h/x/../a\\");
    typed.push(&Marked::secret("s\\t"));
    typed.push_str("/./end");
    let target = Url::parse(&typed).expect("url").target();
    assert_eq!(target.expose(), "/a/s/t/end");
    assert_eq!(target.masked(), format!("/a/{}/end", crate::mask::MASK));
}
