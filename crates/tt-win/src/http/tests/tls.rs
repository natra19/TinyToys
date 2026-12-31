//! TLS against a server with certificates made at test time. No certificate store is touched.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::SystemTime;

use rcgen::{CertificateParams, KeyPair, date_time_ymd};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};

use super::server::{Server, ok};
use super::*;

struct Identity {
    certificate: CertificateDer<'static>,
    key: Vec<u8>,
}

fn identity(name: &str, years: (i32, i32)) -> Identity {
    let mut params = CertificateParams::new(vec![name.to_owned()]).expect("params");
    params.not_before = date_time_ymd(years.0, 1, 1);
    params.not_after = date_time_ymd(years.1, 1, 1);
    let key = KeyPair::generate().expect("key");
    let certificate = params.self_signed(&key).expect("certificate");
    Identity {
        certificate: certificate.der().clone(),
        key: key.serialize_der(),
    }
}

fn config(
    identity: &Identity,
    client_certificate: bool,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> ServerConfig {
    // Deprecated for want of post-quantum key exchange, which a test server does not need; the
    // other provider would need a second C library.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(versions)
        .expect("versions");
    let builder = if client_certificate {
        let mut roots = RootCertStore::empty();
        roots.add(identity.certificate.clone()).expect("root");
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .expect("verifier");
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key.clone()));
    builder
        .with_single_cert(vec![identity.certificate.clone()], key)
        .expect("server certificate")
}

fn server(identity: &Identity) -> Server {
    let config = config(identity, false, rustls::ALL_VERSIONS);
    Server::tls(config, |_, stream| ok(stream, b"secret"))
}

fn refusal(server: &Server, session: &Session) -> (CertificateProblems, Option<Certificate>) {
    match kind(send(session, &tls_request(server.port))) {
        HttpErrorKind::Certificate {
            problems,
            certificate,
        } => (problems, certificate.map(|c| *c)),
        other => panic!("{other:?}"),
    }
}

#[test]
fn refuses_a_wrong_certificate_and_says_why() {
    let session = Session::new().expect("session");
    let good_name = server(&identity("127.0.0.1", (2020, 2090)));
    let (problems, certificate) = refusal(&good_name, &session);
    assert!(problems.untrusted() && !problems.expired(), "{problems:?}");
    assert!(!problems.wrong_host(), "{problems:?}");
    let certificate = certificate.expect("certificate of the refused server");
    assert!(certificate.not_after > SystemTime::now());
    assert!(!certificate.issuer.is_empty());
    assert_ne!(certificate.sha256, [0; 32]);

    let other_name = server(&identity("other.invalid", (2020, 2090)));
    let (problems, _) = refusal(&other_name, &session);
    assert!(problems.wrong_host(), "{problems:?}");

    let expired = server(&identity("127.0.0.1", (2001, 2002)));
    let (problems, _) = refusal(&expired, &session);
    assert!(problems.expired(), "{problems:?}");
    assert!(good_name.heads().is_empty() && expired.heads().is_empty());
}

#[test]
fn ignoring_applies_to_that_request_only() {
    let server = server(&identity("other.invalid", (2001, 2002)));
    let session = Session::new().expect("session");
    refusal(&server, &session);
    let mut ignore = tls_request(server.port);
    ignore.certificates = Certificates::Ignore;
    for _ in 0..3 {
        let mut response = send(&session, &ignore).expect("accepted");
        assert_eq!(body(&mut response).expect("body"), b"secret");
        let tls = response.head().tls.as_ref().expect("tls");
        assert_eq!(tls.version, Some(TlsVersion::Tls13));
        assert!(tls.certificate.is_some());
        assert!(!response.head().reused);
        drop(response);
        // Also while nothing has closed yet, and on the same session.
        refusal(&server, &session);
    }
    let held = send(&session, &ignore).expect("accepted");
    refusal(&server, &session);
    drop(held);
    refusal(&server, &Session::new().expect("another session"));
    assert_eq!(server.heads().len(), 4);
}

#[test]
fn reports_tls_1_2() {
    let identity = identity("127.0.0.1", (2020, 2090));
    let config = config(&identity, false, &[&rustls::version::TLS12]);
    let server = Server::tls(config, |_, stream| ok(stream, b"x"));
    let mut request = tls_request(server.port);
    request.certificates = Certificates::Ignore;
    let response = send(&Session::new().expect("session"), &request).expect("sent");
    let tls = response.head().tls.as_ref().expect("tls");
    assert_eq!(tls.version, Some(TlsVersion::Tls12));
}

#[test]
fn a_server_that_is_not_tls_fails_the_handshake() {
    let server = Server::raw(|mut stream: TcpStream| {
        let mut hello = [0; 4096];
        let _ = stream.read(&mut hello);
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    });
    let session = Session::new().expect("session");
    let error = send(&session, &tls_request(server.port)).expect_err("no TLS there");
    println!("plain server: {error}");
    assert!(
        matches!(
            error.kind,
            HttpErrorKind::Handshake | HttpErrorKind::InvalidResponse
        ),
        "{error}"
    );
}

/// What this cannot prove: that `WINHTTP_NO_CLIENT_CERT_CONTEXT` is what keeps a certificate
/// back. The server asks for one signed by a root made here, which no certificate store
/// holds, so Windows has none to offer either way, and showing otherwise would need a change
/// to the store. It shows that such a server gets no request, and which error comes of it.
#[test]
fn a_server_that_demands_a_client_certificate_gets_nothing() {
    let identity = identity("127.0.0.1", (2020, 2090));
    let config = config(&identity, true, &[&rustls::version::TLS12]);
    let server = Server::tls(config, |_, stream| ok(stream, b"x"));
    let mut request = tls_request(server.port);
    request.certificates = Certificates::Ignore;
    let error = send(&Session::new().expect("session"), &request).expect_err("refused");
    assert_eq!(error.kind, HttpErrorKind::Handshake, "{error}");
    assert!(server.heads().is_empty());
}

#[test]
fn speaks_http_2_when_offered_and_http_1_1_when_told() {
    let identity = identity("127.0.0.1", (2020, 2090));
    let mut config = config(&identity, false, rustls::ALL_VERSIONS);
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let config = Arc::new(config);
    let server = Server::raw(move |stream| {
        let tls = ServerConnection::new(Arc::clone(&config)).expect("tls");
        let mut stream = StreamOwned::new(tls, stream);
        let _ = if stream.conn.complete_io(&mut stream.sock).is_err() {
            Ok(())
        } else if stream.conn.alpn_protocol() == Some(b"h2") {
            serve_h2(&mut stream)
        } else {
            let mut head = [0; 4096];
            stream
                .read(&mut head)
                .and_then(|_| ok(&mut stream, b"one").map(drop))
        };
    });
    let session = Session::new().expect("session");
    for (http2, version, text) in [
        (true, HttpVersion::Http2, &b"two"[..]),
        (false, HttpVersion::Http11, &b"one"[..]),
    ] {
        let mut request = tls_request(server.port);
        request.certificates = Certificates::Ignore;
        request.http2 = http2;
        let mut response = send(&session, &request).expect("sent");
        assert_eq!(response.head().version, version);
        assert_eq!(body(&mut response).expect("body"), text);
        if http2 {
            assert_eq!(response.head().status, 200);
            assert_eq!(response.head().header("x-h"), Some(&b"v"[..]));
        }
    }
}

fn h2_frame(out: &mut impl Write, kind: u8, flags: u8, id: u8, payload: &[u8]) -> io::Result<()> {
    let length = payload.len() as u32;
    out.write_all(&length.to_be_bytes()[1..])?;
    out.write_all(&[kind, flags, 0, 0, 0, id])?;
    out.write_all(payload)
}

/// Greets the client and reads up to the headers of its request.
fn read_h2_request(stream: &mut impl ReadWrite) -> io::Result<()> {
    let mut preface = [0; 24];
    stream.read_exact(&mut preface)?;
    h2_frame(stream, 4, 0, 0, &[])?;
    stream.flush()?;
    loop {
        let mut header = [0; 9];
        stream.read_exact(&mut header)?;
        let length = u32::from_be_bytes([0, header[0], header[1], header[2]]);
        io::copy(
            &mut Read::take(&mut *stream, u64::from(length)),
            &mut io::sink(),
        )?;
        if header[3] == 1 {
            break;
        }
    }
    h2_frame(stream, 4, 1, 0, &[])
}

/// Just enough of HTTP/2 to answer one request.
fn serve_h2(stream: &mut impl ReadWrite) -> io::Result<()> {
    read_h2_request(stream)?;
    // `:status 200` from the static table, then a literal `x-h: v`.
    h2_frame(stream, 1, 4, 1, b"\x88\x00\x03x-h\x01v")?;
    h2_frame(stream, 0, 1, 1, b"two")?;
    stream.flush()?;
    io::copy(stream, &mut io::sink()).map(drop)
}

trait ReadWrite: Read + Write {}
impl<T: Read + Write> ReadWrite for T {}

/// No version below TLS 1.2 is on offer.
///
/// This does **not** prove that our session setting does it: Windows 11 offers none by
/// default either, so the test passes without the setting, and Windows does not let the
/// setting be read back (error 87). It would catch a setting that lets old versions in, and
/// on Windows 10 one that is missing.
#[test]
fn offers_nothing_older_than_tls_1_2() {
    let (sender, hellos) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let server = Server::raw(move |mut stream: TcpStream| {
        let mut header = [0; 5];
        if stream.read_exact(&mut header).is_ok() {
            let mut hello = vec![0; usize::from(u16::from_be_bytes([header[3], header[4]]))];
            if stream.read_exact(&mut hello).is_ok() {
                let _ = sender.lock().expect("sender").send(hello);
            }
        }
    });
    let session = Session::new().expect("session");
    send(&session, &tls_request(server.port)).expect_err("no answer to the hello");
    let hello = hellos.recv().expect("a ClientHello");
    let versions = offered_versions(&hello);
    assert!(!versions.is_empty());
    // GREASE values are far above any real version.
    assert!(versions.iter().all(|&v| v >= 0x0303), "{versions:04x?}");
}

/// The `supported_versions` of a ClientHello, or its own version without that extension.
fn offered_versions(hello: &[u8]) -> Vec<u16> {
    let word = |at: usize| u16::from_be_bytes([hello[at], hello[at + 1]]);
    // Type, length, version, random, then the session id.
    let mut at = 4 + 2 + 32;
    at += 1 + usize::from(hello[at]);
    at += 2 + usize::from(word(at));
    at += 1 + usize::from(hello[at]);
    let end = at + 2 + usize::from(word(at));
    at += 2;
    while at + 4 <= end {
        let (kind, length) = (word(at), usize::from(word(at + 2)));
        if kind == 43 {
            let list = &hello[at + 5..at + 4 + length];
            let (pairs, _) = list.as_chunks::<2>();
            return pairs.iter().map(|&pair| u16::from_be_bytes(pair)).collect();
        }
        at += 4 + length;
    }
    vec![word(4)]
}
