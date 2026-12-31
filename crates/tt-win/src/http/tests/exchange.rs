//! What goes out and what comes back.

use super::server::{Server, ok, read_body, send_raw};
use super::*;

fn echo() -> Server {
    Server::plain(|head, stream| {
        let body = read_body(head, stream)?;
        ok(stream, &body)
    })
}

#[test]
fn sends_every_method_with_its_body() {
    let server = echo();
    let session = Session::new().expect("session");
    let methods = [
        "GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE", "QUERY", "Purge", "query",
        "post",
    ];
    for method in methods {
        let mut request = request(server.port, "/m?q=a%20b&x=\"{}\"");
        request.method = method.to_owned();
        request.body = vec![BodyPart::Bytes(b"a\0b\xff".to_vec())];
        let mut response = send(&session, &request).expect(method);
        assert_eq!(body(&mut response).expect("body"), b"a\0b\xff");
        let sent = if method == "post" { "POST" } else { method };
        let line = format!("{sent} /m?q=a%20b&x=\"{{}}\" HTTP/1.1\r\n");
        let heads = server.heads();
        assert!(heads.last().expect("head").starts_with(&line), "{heads:?}");
    }
    let mut request = request(server.port, "/");
    request.method = "HEAD".to_owned();
    let mut response = send(&session, &request).expect("HEAD");
    assert!(body(&mut response).expect("body").is_empty());
}

#[test]
fn sends_headers_in_order_with_duplicates_utf8_and_empty_values() {
    let server = echo();
    let session = Session::new().expect("session");
    let mut request = request(server.port, "/");
    let headers = [
        ("X-One", "1"),
        ("X-Two", "nguy\u{1ec5}n"),
        ("X-One", "2"),
        ("X-Empty", ""),
        ("Origin", "a"),
        ("Origin", "b"),
    ];
    request.headers = headers.map(|(n, v)| (n.to_owned(), v.to_owned())).to_vec();
    send(&session, &request).expect("sent");
    let head = server.heads().remove(0);
    let sent: Vec<&str> = head
        .lines()
        .filter(|line| line.starts_with("X-") || line.starts_with("Origin"))
        .map(str::trim_end)
        .collect();
    let expected = [
        "X-One: 1",
        "X-Two: nguy\u{1ec5}n",
        "X-One: 2",
        "X-Empty:",
        "Origin: a",
        "Origin: b",
    ];
    assert_eq!(sent, expected);
    assert!(!head.contains("User-Agent"), "{head}");
    assert!(!head.contains("Accept-Encoding"), "{head}");
}

#[test]
fn names_the_header_windows_takes_only_once() {
    let server = echo();
    let session = Session::new().expect("session");
    let mut request = request(server.port, "/");
    for name in ["User-Agent", "content-type", "Authorization", "Host"] {
        let twice = |v: &str| (name.to_owned(), v.to_owned());
        request.headers = vec![twice("a"), twice("b")];
        assert_eq!(
            kind(send(&session, &request)),
            HttpErrorKind::HeaderTwice(1)
        );
    }
    assert!(server.heads().is_empty());
}

#[test]
fn refuses_what_could_split_the_request() {
    let session = Session::new().expect("session");
    let header = |name: &str, value: &str| {
        let mut request = request(1, "/");
        request.headers = vec![(name.to_owned(), value.to_owned())];
        kind(send(&session, &request))
    };
    let bad_headers = [
        ("A", "1\r\nB: 2"),
        ("A", "1\n"),
        ("A", "1\0"),
        ("A\r\nB", "1"),
        ("A:", "1"),
        ("", "1"),
        ("Transfer-Encoding", "chunked"),
        ("content-length", "3"),
    ];
    for (name, value) in bad_headers {
        assert_eq!(header(name, value), HttpErrorKind::InvalidHeader(0));
    }
    for method in ["GET /x", "GET\r\n", "", "CONNECT", "connect"] {
        let mut request = request(1, "/");
        request.method = method.to_owned();
        assert_eq!(kind(send(&session, &request)), HttpErrorKind::InvalidMethod);
    }
    for target in ["x", "/a b", "/a\r\nB: 1", "/a\0", "/a#f", "/\u{e9}"] {
        assert_eq!(
            kind(send(&session, &request(1, target))),
            HttpErrorKind::InvalidUrl
        );
    }
    for host in ["", "a b", "a\r\nb", "a/b", "u@h"] {
        let mut request = request(1, "/");
        request.host = host.to_owned();
        assert_eq!(kind(send(&session, &request)), HttpErrorKind::InvalidUrl);
    }
    let mut request = request(1, "/");
    request.proxy = Proxy::Manual("h:1\r\n".to_owned());
    assert_eq!(kind(send(&session, &request)), HttpErrorKind::InvalidProxy);
}

#[test]
fn older_windows_form_keeps_ascii_and_refuses_the_rest() {
    let session = Session::new().expect("session");
    let held = session
        .pick(&Proxy::None, Certificates::Check, false)
        .expect("session");
    let connect = super::super::handle::Handle::new(
        // SAFETY: an open session and a literal host.
        unsafe {
            windows::Win32::Networking::WinHttp::WinHttpConnect(
                held.handle().raw(),
                windows::core::w!("127.0.0.1"),
                1,
                0,
            )
        },
    )
    .expect("connect");
    let open = super::super::options::open_request(&connect, &request(1, "/")).expect("open");
    let add = |value: &str| {
        let headers = [("X-A".to_owned(), value.to_owned())];
        super::super::headers::add(&open, &headers, None).map_err(|error| error.kind)
    };
    assert_eq!(add("plain"), Ok(()));
    assert_eq!(add("\u{e9}"), Err(HttpErrorKind::InvalidHeader(0)));
    assert_eq!(add(""), Err(HttpErrorKind::InvalidHeader(0)));
    assert!(super::super::headers::narrow_add().is_some());
    assert!(super::super::headers::wire_query().is_some());
}

#[test]
fn keeps_the_bytes_of_response_headers() {
    let high: Vec<u8> = (0x80..=0xff).collect();
    let value = high.clone();
    let server = Server::plain(move |_, stream| {
        stream.write_all(b"HTTP/1.1 201 Made \xc3\xa9 \x80\x9f\r\nX-B: ")?;
        stream.write_all(&value)?;
        send_raw(
            stream,
            b"\r\nSet-Cookie: a=\x80\r\nX-Empty:\r\nset-cookie: b=\x9f\r\nContent-Length: 0\r\n\r\n",
        )?;
        Ok(true)
    });
    let response = send(
        &Session::new().expect("session"),
        &request(server.port, "/"),
    );
    let response = response.expect("sent");
    let head = response.head();
    assert_eq!(head.status, 201);
    // The status text goes the way older Windows takes for everything.
    assert_eq!(head.reason, b"Made \xc3\xa9 \x80\x9f");
    assert_eq!(head.version, HttpVersion::Http11);
    assert_eq!(head.header("x-b"), Some(high.as_slice()));
    assert_eq!(head.header("X-Empty"), Some(&b""[..]));
    assert_eq!(head.headers.len(), 5);
    let cookies: Vec<&[u8]> = head
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(b"set-cookie"))
        .map(|(_, value)| value.as_slice())
        .collect();
    assert_eq!(cookies, [&b"a=\x80"[..], b"b=\x9f"]);
    assert_eq!(head.server.map(|a| a.port()), Some(server.port));
    assert!(head.tls.is_none());
}

#[test]
fn splits_header_text_into_pairs() {
    let raw = b"HTTP/1.1 200 OK\r\nA: 1\r\nB:\r\nA:  x:y \r\n\r\n";
    let pairs = super::super::headers::split_lines(raw);
    let expected = [("A", "1"), ("B", ""), ("A", "x:y")]
        .map(|(n, v)| (n.as_bytes().to_vec(), v.as_bytes().to_vec()));
    assert_eq!(pairs, expected);
}

#[test]
fn follows_no_redirect_keeps_no_cookie_and_answers_no_challenge() {
    let server = Server::plain(|head, stream| {
        let reply: &[u8] = if head.starts_with(b"GET /redirect") {
            b"HTTP/1.1 302 Found\r\nLocation: /next\r\nSet-Cookie: s=1\r\nContent-Length: 0\r\n\r\n"
        } else {
            b"HTTP/1.1 401 No\r\nWWW-Authenticate: Negotiate\r\nWWW-Authenticate: NTLM\r\nWWW-Authenticate: Basic realm=\"r\"\r\nContent-Length: 0\r\n\r\n"
        };
        send_raw(stream, reply)?;
        Ok(true)
    });
    let session = Session::new().expect("session");
    for host in ["127.0.0.1", "localhost"] {
        for target in ["/redirect", "/auth", "/redirect"] {
            let mut request = request(server.port, target);
            request.host = host.to_owned();
            let response = send(&session, &request).expect("sent");
            let expected = if target == "/auth" { 401 } else { 302 };
            assert_eq!(response.head().status, expected);
        }
    }
    let heads = server.heads();
    assert_eq!(heads.len(), 6);
    for head in heads {
        assert!(!head.contains("Cookie:"), "{head}");
        assert!(!head.contains("Authorization"), "{head}");
    }
}

#[test]
fn tells_a_reused_connection_and_reports_phases_and_timing() {
    let server = echo();
    let session = Session::new().expect("session");
    let mut phases = Vec::new();
    let mut first = session
        .send(&request(server.port, "/"), &Cancel::new(), &mut |phase| {
            phases.push(phase)
        })
        .expect("first");
    body(&mut first).expect("body");
    assert!(phases.contains(&Phase::Connecting), "{phases:?}");
    assert_eq!(phases.last(), Some(&Phase::Waiting));
    assert!(!first.head().reused);
    assert!(first.head().timing.connect.is_some());
    assert!(first.head().timing.until_headers >= first.head().timing.waiting);
    let second = send(&session, &request(server.port, "/")).expect("second");
    assert!(second.head().reused);
    assert_eq!(second.head().timing.connect, None);
    assert_eq!(server.connections(), 1);
}

#[test]
fn goes_through_a_manual_proxy_and_answers_no_proxy_challenge() {
    let proxy = Server::plain(|head, stream| {
        if head.starts_with(b"CONNECT") || head.starts_with(b"GET http://secure.invalid") {
            send_raw(
                stream,
                b"HTTP/1.1 407 Proxy\r\nProxy-Authenticate: Negotiate\r\nProxy-Authenticate: NTLM\r\nContent-Length: 0\r\n\r\n",
            )?;
            return Ok(true);
        }
        ok(stream, b"via proxy")
    });
    let session = Session::new().expect("session");
    let mut request = request(80, "/x?y=1");
    request.host = "name.invalid".to_owned();
    request.proxy = Proxy::Manual(format!("127.0.0.1:{}", proxy.port));
    let mut response = send(&session, &request).expect("through the proxy");
    assert_eq!(body(&mut response).expect("body"), b"via proxy");
    assert!(proxy.heads()[0].starts_with("GET http://name.invalid/x?y=1 HTTP/1.1\r\n"));

    request.host = "secure.invalid".to_owned();
    let plain = send(&session, &request).expect("407 is a response");
    assert_eq!(plain.head().status, 407);
    request.https = true;
    request.port = 443;
    match send(&session, &request) {
        Ok(response) => println!("tunnel 407: status {}", response.head().status),
        Err(error) => println!("tunnel 407: {error}"),
    }
    let heads = proxy.heads();
    assert_eq!(heads.len(), 3, "{heads:?}");
    for head in heads {
        assert!(!head.contains("Proxy-Authorization"), "{head}");
    }
}

/// The default path. Windows never sends loopback through a proxy, whatever its settings.
#[test]
fn reaches_loopback_with_the_system_proxy() {
    let server = echo();
    let mut request = request(server.port, "/");
    request.proxy = Proxy::System;
    let session = Session::new().expect("session");
    let cancel = Cancel::new();
    let mut response = session.send(&request, &cancel, &mut |_| {}).expect("sent");
    assert!(body(&mut response).expect("body").is_empty());
    assert_eq!(server.heads().len(), 1);
    drop(response);
    assert_contexts_freed(&cancel);
}

/// A signature covers `Host`: Windows sends the host it connects to in lower case, and a
/// typed header as typed.
#[test]
fn host_goes_out_in_lower_case_unless_typed() {
    let server = echo();
    let session = Session::new().expect("session");
    let port = server.port;
    let sent = |typed: Option<&str>| {
        let mut request = request(port, "/");
        request.host = "LocalHost".to_owned();
        if let Some(typed) = typed {
            request.headers.push(("Host".to_owned(), typed.to_owned()));
        }
        let mut response = send(&session, &request).expect("sent");
        body(&mut response).expect("body");
        server.heads().pop().expect("head")
    };
    let head = sent(None);
    assert!(
        head.contains(&format!("\r\nHost: localhost:{port}\r\n")),
        "{head}"
    );
    let head = sent(Some("Api.Example"));
    assert!(head.contains("\r\nHost: Api.Example\r\n"), "{head}");
}
