//! What may stand for a manual proxy.

use super::super::request::proxy_server;
use super::server::{Server, ok};
use super::*;

#[test]
fn only_a_server_and_port_is_a_proxy() {
    for (address, server) in [
        ("proxy:8080", "proxy:8080"),
        ("http://10.0.0.1:1", "10.0.0.1:1"),
        ("HTTP://a_b-c.d:65535", "a_b-c.d:65535"),
        ("[::1]:8080", "[::1]:8080"),
        ("http://[fe80::1]:3128", "[fe80::1]:3128"),
    ] {
        assert_eq!(proxy_server(address), Some(server), "{address}");
    }
}

/// Windows ignores some of these for an `http` request and would send it, secrets and all,
/// straight to the server. The server here is loopback, which no proxy is asked for, so
/// anything let through would arrive.
#[test]
fn everything_else_is_refused_and_nothing_is_sent() {
    let target = Server::plain(|_, stream| ok(stream, b""));
    let session = Session::new().expect("session");
    let p = target.port;
    let forms = [
        format!("socks=127.0.0.1:{p}"),
        format!("socks5://127.0.0.1:{p}"),
        format!("https=127.0.0.1:{p}"),
        format!("ftp=127.0.0.1:{p}"),
        format!("http=127.0.0.1:{p}"),
        format!("https://127.0.0.1:{p}"),
        format!("http://user:pw@127.0.0.1:{p}"),
        format!("user@127.0.0.1:{p}"),
        format!("127.0.0.1:{p};other:1"),
        format!("127.0.0.1:{p} other:1"),
        format!("127.0.0.1:{p}/"),
        format!("127.0.0.1:{p}\r\n"),
        format!("::1:{p}"),
        format!("[::1:{p}"),
        format!("[nonsense]:{p}"),
        format!("a\\b:{p}"),
        ";".to_owned(),
        String::new(),
        "http://".to_owned(),
        "127.0.0.1".to_owned(),
        "[::1]".to_owned(),
        ":80".to_owned(),
        "host:".to_owned(),
        "host:0".to_owned(),
        "host:65536".to_owned(),
        "host:+80".to_owned(),
    ];
    for form in forms {
        let mut request = request(p, "/");
        request.proxy = Proxy::Manual(form.clone());
        let refused = kind(send(&session, &request));
        assert_eq!(refused, HttpErrorKind::InvalidProxy, "{form:?}");
    }
    assert_eq!(target.connections(), 0);
}

#[test]
fn both_accepted_forms_reach_the_proxy() {
    let proxy = Server::plain(|_, stream| ok(stream, b"via"));
    let session = Session::new().expect("session");
    for scheme in ["", "http://"] {
        let mut request = request(80, "/");
        request.host = "name.invalid".to_owned();
        request.proxy = Proxy::Manual(format!("{scheme}127.0.0.1:{}", proxy.port));
        let mut response = send(&session, &request).expect("through the proxy");
        assert_eq!(body(&mut response).expect("body"), b"via");
    }
}
