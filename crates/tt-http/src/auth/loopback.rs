//! The listener of an OAuth 2 sign-in (RFC 8252 §7.3): 127.0.0.1 only, one path, one answer.
//! It exists between [`Listener::bind`] and the end of [`Listener::wait`] and serves nothing
//! else. Blocking std only, no polling: run `wait` on a worker thread.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::mask::Secrets;

const PATH: &str = "/callback";
/// The request line and headers together. A browser sends the cookies of every port of
/// 127.0.0.1, so this is generous; only the request line and `Host` are kept.
const MAX_HEAD: usize = 64 * 1024;
/// For one connection, from accept to the end of its head.
const CONNECTION_TIME: Duration = Duration::from_secs(5);
/// Connections read at once; a browser may open one before it has anything to say.
const MAX_CONNECTIONS: usize = 8;
/// How long `wait` is normally given.
pub const SIGN_IN_TIME: Duration = Duration::from_secs(5 * 60);
const PAGE: &str = "You can close this tab and return to the app.";

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LoopbackError {
    #[error("Port {0} is in use.")]
    PortInUse(u16),
    #[error("Couldn't wait for the browser.")]
    Listen,
    #[error("Cancelled.")]
    Cancelled,
    #[error("The sign-in failed: no answer in time.")]
    TimedOut,
    /// The server's error code, printable and short.
    #[error("The sign-in failed: {0}.")]
    Refused(String),
}

/// What a redirect with the right state carries.
pub enum Redirected {
    Code(String),
    Refused(String),
}

/// Reads the query of a redirect. `None` for a wrong or missing state, a repeated parameter or
/// neither code nor error: such a request is ignored.
pub fn read_redirect(query: &str, state: &str) -> Option<Redirected> {
    let mut found = [None, None, None];
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let slot = match name {
            "state" => 0,
            "code" => 1,
            "error" => 2,
            _ => continue,
        };
        if found[slot].replace(form_decode(value)?).is_some() {
            return None;
        }
    }
    let [given, code, error] = found;
    if given.as_deref() != Some(state) {
        return None;
    }
    if let Some(error) = error {
        let shown = crate::auth::oauth::shown_error(&error, &Secrets::default());
        return Some(Redirected::Refused(shown));
    }
    code.filter(|code| !code.is_empty()).map(Redirected::Code)
}

fn form_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = text.get(at + 1..at + 3)?;
                if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 2;
            }
            b'+' => out.push(b' '),
            byte => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8(out).ok()
}

enum Message {
    Answer(Redirected),
    Cancel,
}

/// Ends a `wait` from another thread.
#[derive(Clone)]
pub struct Canceller(Sender<Message>);

impl Canceller {
    pub fn cancel(&self) {
        // Nobody waiting any more is fine.
        let _ = self.0.send(Message::Cancel);
    }
}

pub struct Listener {
    socket: TcpListener,
    port: u16,
    sender: Sender<Message>,
    receiver: mpsc::Receiver<Message>,
}

impl Listener {
    /// `None` takes any free port.
    pub fn bind(port: Option<u16>) -> Result<Self, LoopbackError> {
        let wanted = port.unwrap_or(0);
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, wanted)).map_err(|error| {
            // Windows says "access denied" for a port held exclusively.
            match error.kind() {
                io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied if wanted != 0 => {
                    LoopbackError::PortInUse(wanted)
                }
                _ => LoopbackError::Listen,
            }
        })?;
        let port = socket
            .local_addr()
            .map_err(|_| LoopbackError::Listen)?
            .port();
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            socket,
            port,
            sender,
            receiver,
        })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{PATH}", self.port)
    }

    pub fn canceller(&self) -> Canceller {
        Canceller(self.sender.clone())
    }

    /// Blocks until a redirect with `state` arrives, [`Canceller::cancel`] or `limit`, and
    /// returns the code. The port is closed when this returns.
    pub fn wait(self, state: &str, limit: Duration) -> Result<String, LoopbackError> {
        let Self {
            socket,
            port,
            sender,
            receiver,
        } = self;
        let stop = Arc::new(AtomicBool::new(false));
        let expected = Arc::new(Expected {
            state: state.to_owned(),
            host: format!("127.0.0.1:{port}"),
        });
        let stopped = Arc::clone(&stop);
        let acceptor = thread::Builder::new()
            .name("oauth-loopback".into())
            .spawn(move || accept(&socket, &expected, &sender, &stopped))
            .map_err(|_| LoopbackError::Listen)?;
        let result = match receiver.recv_timeout(limit) {
            Ok(Message::Answer(Redirected::Code(code))) => Ok(code),
            Ok(Message::Answer(Redirected::Refused(error))) => Err(LoopbackError::Refused(error)),
            Ok(Message::Cancel) => Err(LoopbackError::Cancelled),
            Err(RecvTimeoutError::Timeout) => Err(LoopbackError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(LoopbackError::Listen),
        };
        stop.store(true, Ordering::SeqCst);
        // `accept` has no time limit: a connection of our own wakes it, and then it is joined.
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        if TcpStream::connect_timeout(&address, CONNECTION_TIME).is_ok() {
            let _ = acceptor.join();
        }
        result
    }
}

struct Expected {
    state: String,
    host: String,
}

/// Owns the listening socket; it closes when this returns.
fn accept(
    socket: &TcpListener,
    expected: &Arc<Expected>,
    sender: &Sender<Message>,
    stop: &AtomicBool,
) {
    let open = Arc::new(AtomicUsize::new(0));
    for connection in socket.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = connection else { continue };
        if open.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            continue;
        }
        open.fetch_add(1, Ordering::SeqCst);
        let (expected, sender, count) = (Arc::clone(expected), sender.clone(), Arc::clone(&open));
        let serving = thread::Builder::new()
            .name("oauth-loopback-request".into())
            .spawn(move || {
                serve(stream, &expected, &sender);
                count.fetch_sub(1, Ordering::SeqCst);
            });
        if serving.is_err() {
            open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn serve(mut stream: TcpStream, expected: &Expected, sender: &Sender<Message>) {
    let Some(head) = read_head(&mut stream) else {
        return;
    };
    let (status, page, answer) = match judge(&head, expected) {
        Judged::Answer(answer) => ("200 OK", PAGE, Some(answer)),
        Judged::WrongState => ("400 Bad Request", "Not the awaited answer.", None),
        Judged::Other => ("404 Not Found", "Nothing here.", None),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    );
    // The answer counts even if the browser is gone before the page.
    let _ = stream.set_write_timeout(Some(CONNECTION_TIME));
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.shutdown(Shutdown::Write);
    if let Some(answer) = answer {
        let _ = sender.send(Message::Answer(answer));
    }
}

/// The request line and `Host` of a head within the size and time limits.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let end = Instant::now() + CONNECTION_TIME;
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let read = stream.read(&mut buffer).ok().filter(|&read| read > 0)?;
        head.extend_from_slice(&buffer[..read]);
        if head.len() > MAX_HEAD {
            return None;
        }
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            return kept_lines(&head);
        }
    }
}

/// The first line and the `Host` headers. Other lines, whatever bytes they hold, are dropped.
fn kept_lines(head: &[u8]) -> Option<String> {
    let mut kept = Vec::new();
    for (at, line) in head.split(|&byte| byte == b'\n').enumerate() {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if at == 0 || line.len() > 5 && line[..5].eq_ignore_ascii_case(b"host:") {
            kept.push(std::str::from_utf8(line).ok()?);
        }
    }
    Some(kept.join("\r\n"))
}

enum Judged {
    Answer(Redirected),
    WrongState,
    Other,
}

/// Only `GET /callback?…` for our own address counts; a page of another site that reaches this
/// port by a name of its own has the wrong `Host`.
fn judge(head: &str, expected: &Expected) -> Judged {
    let mut lines = head.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (request.next(), request.next().unwrap_or_default());
    let host = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("Host"))
        .map(|(_, value)| value.trim());
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method != Some("GET") || path != PATH || host != Some(&expected.host) {
        return Judged::Other;
    }
    read_redirect(query, &expected.state).map_or(Judged::WrongState, Judged::Answer)
}

#[cfg(test)]
mod tests;
