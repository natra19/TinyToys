//! AWS Signature Version 4, in the `Authorization` header.
//!
//! [`sign_wire`] signs one request of a Send; sign again after every redirect, which removes
//! what was added. [`signature`] is the algorithm on plain parts.

mod canonical;

use std::io::{self, Read};

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::hex;
use crate::assemble::{AssembleError, DeferredAuth, HeaderSource, Url, Wire};
use crate::mask::Marked;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
/// The payload "hash" of S3 for a body that is not signed.
pub const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SigV4Error {
    #[error("No value for the AWS {0}.")]
    Missing(&'static str),
    #[error(transparent)]
    Header(#[from] AssembleError),
}

/// What signs. No `Debug` on purpose.
#[derive(Clone, Copy)]
pub struct Key<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

/// What is signed.
pub struct Signable<'a> {
    pub method: &'a str,
    /// The path as sent, without the query.
    pub path: &'a str,
    /// The query as sent, without `?`.
    pub query: &'a str,
    /// Exactly the headers to sign, `host` and `x-amz-date` among them.
    pub headers: &'a [(&'a str, &'a str)],
    /// Lower-case hexadecimal SHA-256 of the body, or [`UNSIGNED_PAYLOAD`].
    pub payload_hash: &'a str,
}

/// The value of the `Authorization` header. `time` is `YYYYMMDDTHHMMSSZ`.
pub fn signature(key: Key<'_>, time: &str, request: &Signable<'_>) -> String {
    let (canonical, signed) = canonical::request(key.service, request);
    let date = time.get(..8).unwrap_or(time);
    let scope = format!("{date}/{}/{}/aws4_request", key.region, key.service);
    let to_sign = format!(
        "{ALGORITHM}\n{time}\n{scope}\n{}",
        sha256(canonical.as_bytes())
    );
    let mut signing = format!("AWS4{}", key.secret_key).into_bytes();
    for part in [date, key.region, key.service, "aws4_request"] {
        signing = hmac(&signing, part.as_bytes());
    }
    let signature = hex(&hmac(&signing, to_sign.as_bytes()));
    format!(
        "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed}, Signature={signature}",
        key.access_key
    )
}

/// `YYYYMMDDTHHMMSSZ` from Unix seconds.
pub fn amz_time(now: i64) -> String {
    jiff::Timestamp::from_second(now)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// SHA-256 in hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The SHA-256 of everything `reader` yields, read in pieces. `cancelled` is asked between
/// pieces; then the error is `Interrupted`.
pub fn hash_reader(mut reader: impl Read, cancelled: &dyn Fn() -> bool) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Ok(hex(&hash.finalize())),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hash.update(&buffer[..read]);
    }
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key)
        .expect("invariant: HMAC takes a key of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Signs a wire whose deferred auth is AWS, adding `x-amz-date`, the session token, for S3
/// `x-amz-content-sha256`, and `Authorization`. Does nothing for other wires and when
/// `Authorization` is typed. Typed `x-amz-date` and `x-amz-content-sha256` are used as typed,
/// which is how `UNSIGNED-PAYLOAD` is asked for. `payload_hash` is that of the body bytes as
/// they will be sent.
pub fn sign_wire(wire: &mut Wire, payload_hash: &str, now: i64) -> Result<(), SigV4Error> {
    let Some(DeferredAuth::Aws {
        access_key,
        secret_key,
        session_token,
        region,
        service,
    }) = wire.deferred.clone()
    else {
        return Ok(());
    };
    wire.headers
        .retain(|header| header.source != HeaderSource::Signed);
    if wire.has_header("Authorization") {
        return Ok(());
    }
    let fields = [
        ("access key", &access_key),
        ("secret key", &secret_key),
        ("region", &region),
        ("service", &service),
    ];
    if let Some((name, _)) = fields.iter().find(|(_, value)| value.is_empty()) {
        return Err(SigV4Error::Missing(name));
    }
    let key = Key {
        access_key: access_key.expose().trim(),
        secret_key: secret_key.expose().trim(),
        region: region.expose().trim(),
        service: service.expose().trim(),
    };
    wire.add_auth_header("x-amz-date", Marked::plain(amz_time(now)))?;
    if !session_token.is_empty() {
        wire.add_auth_header("x-amz-security-token", session_token.clone())?;
    }
    if canonical::is_s3(key.service) {
        wire.add_auth_header("x-amz-content-sha256", Marked::plain(payload_hash))?;
    }
    let value = authorization(wire, key, payload_hash);
    wire.add_auth_header("Authorization", Marked::secret(value))?;
    Ok(())
}

fn authorization(wire: &Wire, key: Key<'_>, payload_hash: &str) -> String {
    let host = sent_host(&wire.url);
    let mut headers: Vec<(&str, &str)> = wire
        .headers
        .iter()
        .map(|h| (h.name.expose(), h.value.expose()))
        .filter(|(name, _)| is_signed(name))
        .collect();
    if !wire.has_header("Host") {
        headers.push(("host", &host));
    }
    let value_of = |wanted: &str| {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, value)| *value)
    };
    let time = value_of("x-amz-date").unwrap_or_default();
    let payload_hash = value_of("x-amz-content-sha256").unwrap_or(payload_hash);
    let target = wire.url.target();
    let (path, query) = target
        .expose()
        .split_once('?')
        .unwrap_or((target.expose(), ""));
    let signable = Signable {
        method: &wire.method,
        path,
        query,
        headers: &headers,
        payload_hash,
    };
    signature(key, time, &signable)
}

/// AWS asks for `host` and the `x-amz-*` headers; the content headers guard the body. Others
/// stay unsigned, as Windows and proxies may rewrite them.
fn is_signed(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("x-amz-") || ["host", "content-type", "content-md5"].contains(&name.as_str())
}

/// The `Host` Windows sends: the host in lower case (as `tt_win`'s loopback test shows), the
/// port only when it is not the default.
fn sent_host(url: &Url) -> String {
    let origin = url.origin();
    let default = if origin.https { 443 } else { 80 };
    if origin.port == default {
        origin.host
    } else {
        format!("{}:{}", origin.host, origin.port)
    }
}

#[cfg(test)]
mod tests;
