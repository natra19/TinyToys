//! What Windows knows about a connection: timing, server address, TLS and certificate.
//! Every query here is best effort: a missing answer is `None`.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, SystemTime};

use windows::Win32::Networking::WinHttp as wh;
use windows::Win32::Security::Cryptography as crypt;
use windows::Win32::System::Performance::QueryPerformanceFrequency;

use super::handle::Handle;
use crate::cert_store;

/// How long the parts took. A part that did not happen, as on a reused connection, is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub lookup: Option<Duration>,
    pub connect: Option<Duration>,
    pub tls: Option<Duration>,
    /// From the body being sent to the response headers.
    pub waiting: Duration,
    /// From the start of the call to the response headers.
    pub until_headers: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsVersion {
    Tls12,
    Tls13,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tls {
    pub version: Option<TlsVersion>,
    pub certificate: Option<Certificate>,
}

/// The server's own certificate.
#[derive(Clone, PartialEq, Eq)]
pub struct Certificate {
    pub subject: String,
    pub issuer: String,
    pub not_before: SystemTime,
    pub not_after: SystemTime,
    pub sha256: [u8; 32],
}

/// Names the server, so it is not printed.
impl fmt::Debug for Certificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Certificate")
    }
}

/// Lookup, connect and TLS handshake as WinHTTP recorded them.
pub(super) fn connection_times(request: &Handle, timing: &mut Timing) {
    let mut times = wh::WINHTTP_REQUEST_TIMES {
        cTimes: wh::WinHttpRequestTimeLast.0 as u32,
        ..Default::default()
    };
    // SAFETY: a plain struct of integers of the passed size.
    let read = unsafe {
        request.query(
            wh::WINHTTP_OPTION_REQUEST_TIMES,
            (&raw mut times).cast(),
            size_of_val(&times),
        )
    };
    let mut frequency = 0i64;
    // SAFETY: a valid out-pointer.
    let counted = unsafe { QueryPerformanceFrequency(&mut frequency) };
    if read.is_err() || counted.is_err() || frequency <= 0 {
        return;
    }
    let at = |entry: wh::WINHTTP_REQUEST_TIME_ENTRY| times.rgullTimes[entry.0 as usize];
    let span = |from: u64, to: u64| {
        (from != 0 && to >= from)
            .then(|| Duration::from_secs_f64((to - from) as f64 / frequency as f64))
    };
    timing.lookup = span(
        at(wh::WinHttpNameResolutionStart),
        at(wh::WinHttpNameResolutionEnd),
    );
    timing.connect = span(
        at(wh::WinHttpConnectionEstablishmentStart),
        at(wh::WinHttpConnectionEstablishmentEnd),
    );
    let handshake_end = [
        wh::WinHttpTlsHandshakeClientLeg3End,
        wh::WinHttpTlsHandshakeClientLeg2End,
        wh::WinHttpTlsHandshakeClientLeg1End,
    ]
    .into_iter()
    .map(at)
    .find(|&end| end != 0);
    timing.tls =
        handshake_end.and_then(|end| span(at(wh::WinHttpTlsHandshakeClientLeg1Start), end));
}

pub(super) fn server_address(request: &Handle) -> Option<SocketAddr> {
    let mut info = wh::WINHTTP_CONNECTION_INFO {
        cbSize: size_of::<wh::WINHTTP_CONNECTION_INFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a plain struct of integers of the passed size.
    unsafe {
        request.query(
            wh::WINHTTP_OPTION_CONNECTION_INFO,
            (&raw mut info).cast(),
            size_of_val(&info),
        )
    }
    .ok()?;
    // SAFETY: `SOCKADDR_STORAGE` is 128 initialised bytes.
    let bytes = unsafe { &*(&raw const info.RemoteAddress).cast::<[u8; 128]>() };
    socket_address(bytes)
}

/// Reads a `sockaddr_in` or `sockaddr_in6`.
fn socket_address(bytes: &[u8; 128]) -> Option<SocketAddr> {
    let port = u16::from_be_bytes([bytes[2], bytes[3]]);
    let address = match u16::from_ne_bytes([bytes[0], bytes[1]]) {
        // AF_INET
        2 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(&bytes[4..8]).ok()?)),
        // AF_INET6
        23 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&bytes[8..24]).ok()?)),
        _ => return None,
    };
    Some(SocketAddr::new(address, port))
}

pub(super) fn tls_version(request: &Handle) -> Option<TlsVersion> {
    // `WINHTTP_SECURITY_INFO` starts with `SecPkgContext_ConnectionInfo.dwProtocol`; the
    // bindings lack the struct, so the buffer is simply larger than it.
    let mut info = [0u32; 1024];
    // SAFETY: integers, and the passed size is that of the buffer.
    unsafe {
        request.query(
            wh::WINHTTP_OPTION_SECURITY_INFO,
            info.as_mut_ptr().cast(),
            size_of_val(&info),
        )
    }
    .ok()?;
    // `SP_PROT_TLS1_2_CLIENT` and `SP_PROT_TLS1_3_CLIENT`.
    match info[0] {
        0x800 => Some(TlsVersion::Tls12),
        0x2000 => Some(TlsVersion::Tls13),
        _ => None,
    }
}

/// The certificate context WinHTTP hands out, freed on drop.
struct Context(*const crypt::CERT_CONTEXT);

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the query gave us this reference to release.
        let _ = unsafe { crypt::CertFreeCertificateContext(Some(self.0)) };
    }
}

pub(super) fn certificate(request: &Handle) -> Option<Certificate> {
    let mut pointer: *const crypt::CERT_CONTEXT = std::ptr::null();
    // SAFETY: the option writes one pointer.
    unsafe {
        request.query(
            wh::WINHTTP_OPTION_SERVER_CERT_CONTEXT,
            (&raw mut pointer).cast(),
            size_of_val(&pointer),
        )
    }
    .ok()?;
    if pointer.is_null() {
        return None;
    }
    let context = Context(pointer);
    // SAFETY: a live context, whose info lives as long as it does.
    let info = unsafe { (*context.0).pCertInfo.as_ref() }?;
    let mut sha256 = [0u8; 32];
    let mut len = sha256.len() as u32;
    // SAFETY: a live context and a buffer of the passed length.
    unsafe {
        crypt::CertGetCertificateContextProperty(
            context.0,
            crypt::CERT_SHA256_HASH_PROP_ID,
            Some(sha256.as_mut_ptr().cast()),
            &mut len,
        )
    }
    .ok()?;
    // SAFETY: a live context.
    let (subject, issuer) = unsafe {
        (
            cert_store::name(context.0, 0),
            cert_store::name(context.0, crypt::CERT_NAME_ISSUER_FLAG),
        )
    };
    Some(Certificate {
        subject,
        issuer,
        not_before: cert_store::system_time(info.NotBefore),
        not_after: cert_store::system_time(info.NotAfter),
        sha256,
    })
}
