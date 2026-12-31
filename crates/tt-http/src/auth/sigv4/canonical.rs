//! The canonical request.

use super::Signable;
use crate::mask::{is_unreserved, percent};

/// S3 signs the path as it is, encoded once.
pub(super) fn is_s3(service: &str) -> bool {
    service.starts_with("s3")
}

/// The canonical request and the list of signed headers.
pub(super) fn request(service: &str, request: &Signable<'_>) -> (String, String) {
    let mut headers: Vec<(String, String)> = Vec::new();
    for (name, value) in request.headers {
        let name = name.to_ascii_lowercase();
        // Trimmed, and runs of spaces made one.
        let value = value
            .split([' ', '\t'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        match headers.iter_mut().find(|(other, _)| *other == name) {
            Some((_, values)) => {
                values.push(',');
                values.push_str(&value);
            }
            None => headers.push((name, value)),
        }
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let signed = headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let lines: String = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    let text = format!(
        "{}\n{}\n{}\n{lines}\n{signed}\n{}",
        request.method,
        path(service, request.path),
        query(request.query),
        request.payload_hash
    );
    (text, signed)
}

/// For S3 each segment is decoded and encoded once. Every other service has the path
/// normalised and the sent form encoded again.
fn path(service: &str, path: &str) -> String {
    let encode = encode_bytes;
    let out = if is_s3(service) {
        path.split('/')
            .map(|segment| encode(&decode(segment, false)))
            .collect::<Vec<_>>()
            .join("/")
    } else {
        let mut kept: Vec<&str> = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    kept.pop();
                }
                _ => kept.push(segment),
            }
        }
        let mut out: String = kept
            .iter()
            .map(|segment| format!("/{}", encode(segment.as_bytes())))
            .collect();
        if path.ends_with('/') {
            out.push('/');
        }
        out
    };
    if out.is_empty() { "/".to_owned() } else { out }
}

/// Every name and value encoded, then sorted.
fn query(query: &str) -> String {
    let mut pairs: Vec<(String, String)> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (
                encode_bytes(&decode(name, true)),
                encode_bytes(&decode(value, true)),
            )
        })
        .collect();
    pairs.sort();
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// `UriEncode` of AWS: everything but the unreserved characters, hexadecimal in upper case.
fn encode_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => percent(text, |b| !is_unreserved(b)),
        Err(_) => bytes
            .iter()
            .map(|&b| {
                if is_unreserved(b) {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect(),
    }
}

/// Undoes `%xx`, and in a query `+` for a space. A `%` that starts no escape stays.
fn decode(text: &str, plus_is_space: bool) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digit = |offset: usize| {
            bytes
                .get(at + offset)
                .and_then(|&b| char::from(b).to_digit(16))
        };
        match (bytes[at], digit(1), digit(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
                continue;
            }
            (b'+', ..) if plus_is_space => out.push(b' '),
            (byte, ..) => out.push(byte),
        }
        at += 1;
    }
    out
}
