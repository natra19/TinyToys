//! The test server of the HTTP scenarios, on 127.0.0.1 only, plain or with a certificate made
//! at test time. It records what arrives and closes each connection after one answer.
//!
//! `/login` answers a token, `/redirect?to=<url>` answers 302, `/delay` never answers and
//! counts the client that gives up, anything else echoes what it got.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rcgen::{CertificateParams, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

pub const TOKEN: &str = "TT-HC05-TOKEN";
const MOST: usize = 64 * 1024;

/// One request as it arrived.
#[derive(Clone)]
pub struct Seen {
    pub method: String,
    pub target: String,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }
}

#[derive(Default)]
struct Log {
    seen: Mutex<Vec<Seen>>,
    connections: AtomicUsize,
    given_up: AtomicUsize,
    stop: AtomicBool,
}

pub struct Server {
    pub port: u16,
    scheme: &'static str,
    log: Arc<Log>,
}

impl Server {
    pub fn start() -> Self {
        Self::run(None)
    }

    /// With a self-signed certificate for 127.0.0.1 that no store holds.
    pub fn start_tls() -> Self {
        Self::run(Some(Arc::new(tls_config())))
    }

    fn run(tls: Option<Arc<ServerConfig>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("address").port();
        listener.set_nonblocking(true).expect("listener");
        let log = Arc::new(Log::default());
        let shared = Arc::clone(&log);
        let scheme = if tls.is_some() { "https" } else { "http" };
        thread::spawn(move || {
            while !shared.stop.load(SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                };
                shared.connections.fetch_add(1, SeqCst);
                let (log, tls) = (Arc::clone(&shared), tls.clone());
                thread::spawn(move || accept(stream, tls, &log));
            }
        });
        Self { port, scheme, log }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}://127.0.0.1:{}{path}", self.scheme, self.port)
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.log.seen.lock().expect("server log").clone()
    }

    pub fn connections(&self) -> usize {
        self.log.connections.load(SeqCst)
    }

    /// Requests to `/delay` whose client closed the connection.
    pub fn given_up(&self) -> usize {
        self.log.given_up.load(SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.log.stop.store(true, SeqCst);
    }
}

fn tls_config() -> ServerConfig {
    let params = CertificateParams::new(vec!["127.0.0.1".to_owned()]).expect("params");
    let key = KeyPair::generate().expect("key");
    let certificate = params.self_signed(&key).expect("certificate");
    // Deprecated for want of post-quantum key exchange, which a test server does not need.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], key)
        .expect("server certificate")
}

fn accept(stream: TcpStream, tls: Option<Arc<ServerConfig>>, log: &Log) {
    let timeout = Some(Duration::from_secs(60));
    if stream.set_nonblocking(false).is_err() || stream.set_read_timeout(timeout).is_err() {
        return;
    }
    // a client that refuses the certificate ends here: nothing of a request arrives
    let _ = match tls.map(ServerConnection::new) {
        None => answer(stream, log),
        Some(Ok(connection)) => answer(StreamOwned::new(connection, stream), log),
        Some(Err(_)) => Ok(()),
    };
}

fn answer(mut stream: impl Read + Write, log: &Log) -> io::Result<()> {
    let Some(seen) = read_request(&mut stream)? else {
        return Ok(());
    };
    log.seen.lock().expect("server log").push(seen.clone());
    let path = seen.target.split('?').next().unwrap_or_default();
    let (status, extra, body) = match path {
        "/delay" => {
            // nothing is answered; the read ends when the client gives up
            if matches!(stream.read(&mut [0; 16]), Ok(0) | Err(_)) {
                log.given_up.fetch_add(1, SeqCst);
            }
            return Ok(());
        }
        "/redirect" => {
            let to = seen.target.split_once("to=").map_or("/", |(_, to)| to);
            ("302 Found", format!("Location: {to}\r\n"), String::new())
        }
        "/login" => (
            "200 OK",
            String::new(),
            serde_json::json!({ "token": TOKEN }).to_string(),
        ),
        _ => ("200 OK", String::new(), echo(&seen)),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

/// The method, target and body only: headers may hold what must not show in the response.
fn echo(seen: &Seen) -> String {
    serde_json::json!({
        "seen_method": seen.method,
        "seen_target": seen.target,
        "seen_body": String::from_utf8_lossy(&seen.body),
    })
    .to_string()
}

fn read_request(stream: &mut impl Read) -> io::Result<Option<Seen>> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let mut more = |bytes: &mut Vec<u8>| -> io::Result<bool> {
        let read = stream.read(&mut chunk)?;
        bytes.extend_from_slice(&chunk[..read]);
        Ok(read > 0 && bytes.len() <= MOST)
    };
    let end = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if !more(&mut bytes)? {
            return Ok(None);
        }
    };
    let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let method = first.next().unwrap_or_default().to_owned();
    let target = first.next().unwrap_or_default().to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let start = end + 4;
    while bytes.len() < start + length {
        if !more(&mut bytes)? {
            return Ok(None);
        }
    }
    Ok(Some(Seen {
        method,
        target,
        headers,
        body: bytes[start..start + length].to_vec(),
    }))
}
