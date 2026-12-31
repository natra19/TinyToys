use super::*;

const LIMIT: Duration = Duration::from_secs(20);

fn port_of(listener: &Listener) -> u16 {
    listener.port
}

fn ask(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    // A refused oversized request may end in a reset.
    let _ = stream.read_to_string(&mut answer);
    answer
}

fn get(port: u16, target: &str) -> String {
    ask(
        port,
        &format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
    )
}

fn waiting(
    listener: Listener,
    limit: Duration,
) -> thread::JoinHandle<Result<String, LoopbackError>> {
    thread::spawn(move || listener.wait("S", limit))
}

fn closed(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_err()
}

#[test]
fn only_the_right_request_ends_the_wait() {
    let listener = Listener::bind(None).unwrap();
    let port = port_of(&listener);
    assert_eq!(
        listener.redirect_uri(),
        format!("http://127.0.0.1:{port}/callback")
    );
    let waiter = waiting(listener, LIMIT);
    // A connection that says nothing does not hold up the others.
    let _idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    assert!(get(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
    assert!(get(port, "/callback/x?code=a&state=S").starts_with("HTTP/1.1 404"));
    assert!(get(port, "/callback?code=a&state=T").starts_with("HTTP/1.1 400"));
    let rebound = "GET /callback?code=a&state=S HTTP/1.1\r\nHost: evil.test\r\n\r\n";
    assert!(ask(port, rebound).starts_with("HTTP/1.1 404"));
    let post = format!("POST /callback?code=a&state=S HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    assert!(ask(port, &post).starts_with("HTTP/1.1 404"));
    let huge = format!("GET /callback?x={} HTTP/1.1\r\n\r\n", "a".repeat(MAX_HEAD));
    assert_eq!(ask(port, &huge), "");
    let page = get(port, "/callback?code=good&state=S");
    assert!(page.starts_with("HTTP/1.1 200 OK"));
    assert!(page.ends_with(PAGE));
    assert_eq!(waiter.join().unwrap(), Ok("good".to_owned()));
    assert!(closed(port));
}

#[test]
fn refusal_cancel_time_and_taken_port() {
    let listener = Listener::bind(None).unwrap();
    let port = port_of(&listener);
    assert_eq!(
        Listener::bind(Some(port)).err(),
        Some(LoopbackError::PortInUse(port))
    );
    let waiter = waiting(listener, LIMIT);
    get(port, "/callback?error=access_denied&state=S");
    let error = waiter.join().unwrap().unwrap_err();
    assert_eq!(error.to_string(), "The sign-in failed: access_denied.");

    let listener = Listener::bind(None).unwrap();
    let (port, canceller) = (port_of(&listener), listener.canceller());
    let waiter = waiting(listener, LIMIT);
    canceller.cancel();
    assert_eq!(waiter.join().unwrap(), Err(LoopbackError::Cancelled));
    assert!(closed(port));

    let listener = Listener::bind(None).unwrap();
    let port = port_of(&listener);
    let waiter = waiting(listener, Duration::from_millis(50));
    assert_eq!(waiter.join().unwrap(), Err(LoopbackError::TimedOut));
    assert!(closed(port));
}

#[test]
fn cookies_of_other_local_tools_do_not_break_the_sign_in() {
    let listener = Listener::bind(None).unwrap();
    let port = port_of(&listener);
    let waiter = waiting(listener, LIMIT);
    let mut request = format!(
        "GET /callback?code=good&state=S HTTP/1.1\r\nCookie: a={}\r\nX-Raw: ",
        "c".repeat(40 * 1024)
    )
    .into_bytes();
    // Not UTF-8: a line that is dropped may hold anything.
    request.extend_from_slice(b"\xff\xfe\r\n");
    request.extend_from_slice(format!("hOsT: 127.0.0.1:{port}\r\n\r\n").as_bytes());
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    stream.write_all(&request).unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
    assert_eq!(waiter.join().unwrap(), Ok("good".to_owned()));
}
