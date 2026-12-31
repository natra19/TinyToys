//! A scripted HTTP server on 127.0.0.1.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rustls::{ServerConfig, ServerConnection, StreamOwned};

pub trait Duplex: Read + Write {}
impl<T: Read + Write> Duplex for T {}

/// Gets the head of one request (up to the blank line) and answers on the stream. Returns
/// whether the connection stays open for the next one.
pub type Handler = dyn Fn(&[u8], &mut dyn Duplex) -> io::Result<bool> + Send + Sync;

pub struct Server {
    pub port: u16,
    heads: Arc<Mutex<Vec<Vec<u8>>>>,
    connections: Arc<AtomicUsize>,
}

impl Server {
    pub fn plain(
        handler: impl Fn(&[u8], &mut dyn Duplex) -> io::Result<bool> + Send + Sync + 'static,
    ) -> Self {
        Self::start(None, Arc::new(handler))
    }

    pub fn tls(
        config: ServerConfig,
        handler: impl Fn(&[u8], &mut dyn Duplex) -> io::Result<bool> + Send + Sync + 'static,
    ) -> Self {
        Self::start(Some(Arc::new(config)), Arc::new(handler))
    }

    /// Hands every connection to `serve` as it is.
    pub fn raw(serve: impl Fn(TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&connections);
        let serve = Arc::new(serve);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                counted.fetch_add(1, Ordering::SeqCst);
                let serve = Arc::clone(&serve);
                std::thread::spawn(move || serve(stream));
            }
        });
        Self {
            port,
            heads: Arc::default(),
            connections,
        }
    }

    fn start(config: Option<Arc<ServerConfig>>, handler: Arc<Handler>) -> Self {
        let heads: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let log = Arc::clone(&heads);
        let mut server = Self::raw(move |stream| {
            // Failures are the client's business: it drops connections on purpose.
            let _ = match &config {
                None => converse(stream, &log, &*handler),
                Some(config) => ServerConnection::new(Arc::clone(config))
                    .map_err(io::Error::other)
                    .and_then(|tls| converse(StreamOwned::new(tls, stream), &log, &*handler)),
            };
        });
        server.heads = heads;
        server
    }

    /// The head of every request so far.
    pub fn heads(&self) -> Vec<String> {
        let heads = self.heads.lock().expect("log");
        heads
            .iter()
            .map(|head| String::from_utf8_lossy(head).into_owned())
            .collect()
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

fn converse(
    mut stream: impl Read + Write,
    log: &Mutex<Vec<Vec<u8>>>,
    handler: &Handler,
) -> io::Result<()> {
    loop {
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte)? == 0 {
                return Ok(());
            }
            head.push(byte[0]);
        }
        log.lock().expect("log").push(head.clone());
        if !handler(&head, &mut stream)? {
            stream.flush()?;
            return Ok(());
        }
    }
}

pub fn content_length(head: &[u8]) -> u64 {
    String::from_utf8_lossy(head)
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().ok())?
        })
        .unwrap_or(0)
}

pub fn read_body(head: &[u8], stream: &mut dyn Duplex) -> io::Result<Vec<u8>> {
    let mut body = vec![0; content_length(head) as usize];
    stream.read_exact(&mut body)?;
    Ok(body)
}

/// A `200` with a length, keeping the connection.
pub fn ok(stream: &mut dyn Duplex, body: &[u8]) -> io::Result<bool> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(true)
}

pub fn send_raw(stream: &mut dyn Duplex, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    stream.flush()
}

/// Says nothing more and waits for the client to go away.
pub fn stall(stream: &mut dyn Duplex) -> io::Result<bool> {
    let mut buffer = [0; 4096];
    while stream.read(&mut buffer)? > 0 {}
    Ok(false)
}

/// Accepts, never reads and never answers, and gives up after a few seconds so that its own
/// handles do not count against the client's.
pub fn deaf() -> Server {
    Server::raw(|stream| {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let _ = stream.shutdown(Shutdown::Both);
    })
}
