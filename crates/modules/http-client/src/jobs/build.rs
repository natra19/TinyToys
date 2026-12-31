//! From a wire to the request the transport takes: headers, body, files, certificate and the
//! AWS signature of the hop.

use std::io::{Read, Seek, SeekFrom};

use tt_http::assemble::{DeferredAuth, Origin, Part, Wire, WireBody};
use tt_http::auth::sigv4;
use tt_http::multipart::{self, Segment};
use tt_win::http::{BodyPart, Cancel, Certificates, HttpError, HttpErrorKind, Request};

use crate::adapters;
use crate::request::prepare::{Prepared, origin_text};
use crate::response::errors::Failure;

/// The bytes of the multipart body, the files from the handles the gate judged, in order.
fn multipart_body(
    prepared: &Prepared,
    wire: &Wire,
    parts: &[Part],
) -> Result<Vec<BodyPart>, Failure> {
    let lengths: Vec<u64> = prepared.files.iter().map(|file| file.length).collect();
    let layout = multipart::layout(parts, &multipart::boundary_of(wire), &lengths)
        .map_err(|_| Failure::Crashed)?;
    layout
        .segments
        .into_iter()
        .map(|segment| match segment {
            Segment::Bytes(bytes) => Ok(BodyPart::Bytes(bytes)),
            Segment::File { index, .. } => file_part(prepared, index),
        })
        .collect()
}

/// The handle `trust::files::gate` judged, never the path again.
fn file_part(prepared: &Prepared, index: usize) -> Result<BodyPart, Failure> {
    let ready = prepared.files.get(index).ok_or(Failure::Crashed)?;
    let file = ready.file.try_clone().map_err(|_| Failure::Store)?;
    Ok(BodyPart::File(file))
}

/// The body parts read from the start, as one stream. A file handle shares its position with
/// the transport, which reads by offset.
struct Parts<'a> {
    parts: &'a mut [BodyPart],
    at: usize,
    offset: usize,
}

impl Read for Parts<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        while let Some(part) = self.parts.get_mut(self.at) {
            let read = match part {
                BodyPart::Bytes(bytes) => {
                    let mut rest = &bytes[self.offset.min(bytes.len())..];
                    rest.read(buffer)?
                }
                BodyPart::File(file) => {
                    if self.offset == 0 {
                        file.seek(SeekFrom::Start(0))?;
                    }
                    file.read(buffer)?
                }
            };
            if read > 0 {
                self.offset += read;
                return Ok(read);
            }
            self.at += 1;
            self.offset = 0;
        }
        Ok(0)
    }
}

/// Signs this hop, if its auth is AWS. `body` is what will be sent.
fn sign(wire: &mut Wire, body: &mut [BodyPart], cancel: &Cancel) -> Result<(), Failure> {
    if !matches!(wire.deferred, Some(DeferredAuth::Aws { .. })) {
        return Ok(());
    }
    let parts = Parts {
        parts: body,
        at: 0,
        offset: 0,
    };
    let hash = sigv4::hash_reader(parts, &|| cancel.is_cancelled()).map_err(|_| {
        if cancel.is_cancelled() {
            Failure::Http(HttpError::from(HttpErrorKind::Cancelled))
        } else {
            Failure::Store
        }
    })?;
    let now = adapters::now_ms() / 1000;
    // the fields were checked before the send
    sigv4::sign_wire(wire, &hash, now).map_err(|_| Failure::Crashed)
}

/// Signs `wire` where it asks for it and turns it into the request.
pub(crate) fn request_of(
    prepared: &Prepared,
    wire: &mut Wire,
    cancel: &Cancel,
) -> Result<Request, Failure> {
    let mut body = match &wire.body {
        WireBody::None => Vec::new(),
        WireBody::Text(text) => vec![BodyPart::Bytes(text.expose().as_bytes().to_vec())],
        WireBody::File { .. } => vec![file_part(prepared, 0)?],
        WireBody::Multipart(parts) => multipart_body(prepared, wire, parts)?,
    };
    sign(wire, &mut body, cancel)?;
    let Origin { https, host, port } = wire.url.origin();
    let mut request = Request::new(https, host, port);
    request.method = wire.method.clone();
    request.target = wire.url.target().expose().to_owned();
    request.headers = wire
        .headers
        .iter()
        .map(|h| (h.name.expose().to_owned(), h.value.expose().to_owned()))
        .collect();
    request.body = body;
    request.proxy = prepared.proxy.clone();
    let origin = origin_text(&wire.url.origin());
    request.certificates = if prepared.unchecked.contains(&origin) {
        Certificates::Ignore
    } else {
        Certificates::Check
    };
    // only for a hop that asks for it, and only to the origin it was chosen for
    if wire.deferred == Some(DeferredAuth::ClientCert)
        && let Some((chosen_for, thumbprint)) = &prepared.certificate
        && *chosen_for == origin
    {
        request.client_certificate = Some(thumbprint.clone());
    }
    request.http2 = prepared.http2;
    request.timeout = prepared.timeout;
    Ok(request)
}
