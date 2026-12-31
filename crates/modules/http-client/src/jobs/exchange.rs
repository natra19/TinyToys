//! One Send from the first byte to the last: redirects, decoding, limits, truncation. Runs on
//! the request's own thread. Nothing here logs.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tt_http::assemble::Origin;
use tt_http::assemble::{PartValue, Url, Wire, WireBody};
use tt_http::auth::digest::{self, Digest};
use tt_http::auth::oauth;
use tt_http::capture::{self, CaptureError, Captured};
use tt_http::decode::{self, DecodeError, Decoder};
use tt_http::mask;
use tt_http::multipart;
use tt_http::redirect;
use tt_win::http::{Cancel, Certificates, HttpError, HttpVersion, Phase};

use super::build::request_of;
use super::stream::{self, Watch};
use super::timeline::Trace;
use super::transport::{Incoming, Transport};
use crate::adapters;
use crate::request::prepare::Prepared;
use crate::response::body::Bytes;
use crate::response::errors::{Failure, describe};
use crate::response::{Hop, Outcome};

/// How often the number of received bytes is told.
const TELL_EVERY: Duration = Duration::from_millis(100);
pub(crate) const NOT_SENT_ON: &str =
    "The redirect to another host would send a secret, so it was not followed.";

/// Asked when a redirect would take a secret to another host: may it? Blocks while the user
/// decides.
/// Whether a body reads a file from disk.
pub(crate) fn sends_file(body: &WireBody) -> bool {
    match body {
        WireBody::File { .. } => true,
        WireBody::Multipart(parts) => parts
            .iter()
            .any(|part| matches!(part.value, PartValue::File(_))),
        WireBody::None | WireBody::Text(_) => false,
    }
}

/// Asked with the next request of a redirect.
pub(crate) type Approve<'a> = dyn Fn(&Wire) -> bool + 'a;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Progress {
    Phase(Phase),
    Downloaded(u64),
}

pub(crate) struct Settings {
    pub(crate) tmp: PathBuf,
    /// The most decoded bytes; [`decode::MAX_DECODED`] outside tests.
    pub(crate) limit: u64,
    /// `Stop` and the live view of an event stream.
    pub(crate) watch: Watch,
    /// What happens, for the Timeline tab.
    pub(crate) trace: Trace,
}

fn header_values(response: &dyn Incoming, name: &str) -> Vec<String> {
    response
        .head()
        .headers
        .iter()
        .filter(|(found, _)| found.eq_ignore_ascii_case(name.as_bytes()))
        .map(|(_, value)| decode::header_text(value))
        .collect()
}

struct Received {
    body: Bytes,
    broken: Option<DecodeError>,
    truncated: Option<(u64, u64)>,
}

/// Reads the body, decoding it. The bytes as received are kept beside it until the decoding
/// has succeeded.
fn read(
    response: &mut dyn Incoming,
    method: &str,
    settings: &Settings,
    progress: &dyn Fn(Progress),
) -> Result<Received, Failure> {
    let encodings = header_values(response, "Content-Encoding");
    let encoded = encodings
        .iter()
        .flat_map(|v| v.split(','))
        .any(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "identity"));
    let status = response.head().status;
    let length = header_values(response, "Content-Length").into_iter().next();
    let (mut decoder, mut broken) =
        match Decoder::new(encodings.iter().map(String::as_str), settings.limit) {
            Ok(decoder) => (Some(decoder), None),
            Err(error) => (None, Some(error)),
        };
    let mut decoded = Bytes::default();
    let mut raw = Bytes::default();
    let mut told = Instant::now();
    while let Some(chunk) = response.chunk().map_err(Failure::Http)? {
        if encoded {
            if raw.len() + chunk.len() as u64 > settings.limit {
                return Err(Failure::TooLarge);
            }
            raw.push(chunk, &settings.tmp).map_err(|_| Failure::Store)?;
        }
        if let Some(active) = &mut decoder {
            let mut stored: io::Result<()> = Ok(());
            let result = catch_unwind(AssertUnwindSafe(|| {
                active.push(chunk, &mut |piece| {
                    if stored.is_ok() {
                        stored = decoded.push(piece, &settings.tmp);
                    }
                })
            }));
            stored.map_err(|_| Failure::Store)?;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(DecodeError::TooLarge)) => return Err(Failure::TooLarge),
                Ok(Err(error)) => (decoder, broken) = (None, Some(error)),
                // a decoder that panicked: the bytes are shown as received
                Err(_) => {
                    (decoder, broken) = (None, Some(DecodeError::Broken(encodings.join(", "))));
                }
            }
        }
        if told.elapsed() >= TELL_EVERY {
            told = Instant::now();
            progress(Progress::Downloaded(response.received()));
        }
    }
    let truncated = decode::truncated(method, status, length.as_deref(), response.received());
    if let Some(mut active) = decoder {
        let mut stored: io::Result<()> = Ok(());
        let result = catch_unwind(AssertUnwindSafe(|| {
            active.finish(&mut |piece| {
                if stored.is_ok() {
                    stored = decoded.push(piece, &settings.tmp);
                }
            })
        }));
        stored.map_err(|_| Failure::Store)?;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(DecodeError::TooLarge)) => return Err(Failure::TooLarge),
            Ok(Err(error)) => broken = Some(error),
            Err(_) => broken = Some(DecodeError::Broken(encodings.join(", "))),
        }
    }
    // a cut body is shown as far as it could be read
    let show_raw = encoded && broken.is_some() && !(truncated.is_some() && decoded.len() > 0);
    Ok(Received {
        body: if show_raw { raw } else { decoded },
        broken: broken.filter(|_| show_raw),
        truncated,
    })
}

pub(crate) fn version_text(version: HttpVersion) -> &'static str {
    match version {
        HttpVersion::Http10 => "HTTP/1.0",
        HttpVersion::Http11 => "HTTP/1.1",
        HttpVersion::Http2 => "HTTP/2",
    }
}

/// `Sent` as `mask` builds it, with the multipart body as it went out.
fn sent_of(prepared: &Prepared, wire: &Wire, version: HttpVersion) -> mask::Sent {
    let lengths: Vec<u64> = prepared.files.iter().map(|file| file.length).collect();
    let mut sent = mask::sent(
        wire,
        version_text(version),
        lengths.first().copied().unwrap_or(0),
    );
    if let WireBody::Multipart(parts) = &wire.body
        && let Ok((body, cut)) = multipart::preview(parts, &multipart::boundary_of(wire), &lengths)
    {
        sent.body = body;
        sent.body_truncated = cut;
    }
    sent
}

/// Reads the captures of a response. The body is read only when a row needs it.
fn captures(
    prepared: &Prepared,
    outcome: &Outcome,
    set_cookies: &[(Origin, String)],
    decoded: bool,
) -> Vec<Result<Captured, CaptureError>> {
    if prepared.captures.is_empty() {
        return Vec::new();
    }
    let body = (decoded && outcome.body.len() <= crate::response::show::PRETTY_LIMIT)
        .then(|| outcome.body.read(usize::MAX).ok())
        .flatten()
        .and_then(
            |bytes| match decode::text(&bytes, outcome.header("Content-Type")) {
                decode::Text::Text { text, .. } => Some(text),
                decode::Text::Binary => None,
            },
        );
    capture::capture(
        &prepared.captures,
        &capture::Response {
            origin: &outcome.origin,
            status: outcome.status,
            headers: &outcome.headers,
            set_cookies,
            body: body.as_deref(),
            truncated: outcome.truncated,
        },
    )
}

fn is_event_stream(response: &dyn Incoming) -> bool {
    (200..300).contains(&response.head().status)
        && header_values(response, "Content-Type")
            .first()
            .is_some_and(|t| {
                let media = t.split(';').next().unwrap_or("").trim();
                media.eq_ignore_ascii_case("text/event-stream")
            })
}

fn read_stream(
    response: &mut dyn Incoming,
    settings: &Settings,
) -> Result<(Received, Option<String>), Failure> {
    let encodings = header_values(response, "Content-Encoding");
    // the request's timeout was for the headers: a quiet stream is not a dead one
    response.wait_without_limit();
    let streamed = stream::read(response, &encodings, settings)?;
    let events = match streamed.events {
        1 => "1 event".to_owned(),
        n => format!("{n} events"),
    };
    let note = match streamed.note {
        Some(note) => format!("{note} {events} arrived."),
        None => format!("The stream ended after {events}."),
    };
    let received = Received {
        body: streamed.body,
        broken: None,
        truncated: None,
    };
    Ok((received, Some(note)))
}

/// Follows redirects and reads the final response. A cancelled send ends in
/// `Failure::Http` with `Cancelled`.
pub(crate) fn run(
    transport: &dyn Transport,
    prepared: &Prepared,
    settings: &Settings,
    cancel: &Cancel,
    progress: &dyn Fn(Progress),
    approve: &Approve,
) -> Result<Outcome, Failure> {
    let result = follow(transport, prepared, settings, cancel, progress, approve);
    match &result {
        Ok(_) => settings.trace.finish(),
        Err(failure) => {
            let stopped = cancel.is_cancelled();
            let why = describe(failure, prepared.timeout.as_secs()).sentence;
            settings.trace.fail(&why, stopped);
        }
    }
    result
}

fn follow(
    transport: &dyn Transport,
    prepared: &Prepared,
    settings: &Settings,
    cancel: &Cancel,
    progress: &dyn Fn(Progress),
    approve: &Approve,
) -> Result<Outcome, Failure> {
    let started = Instant::now();
    let mut wire = prepared.wire.clone();
    let mut chain = Vec::new();
    let mut unchecked = false;
    let cookies = |url: &Url| prepared.jar.as_ref().and_then(|jar| jar.header(url));
    let mut set_cookies = Vec::new();
    // kept over the hops: it counts its answers and allows one `stale` retry
    let mut digest = Digest::new();
    let mut unanswered = None;
    let trace = &settings.trace;
    let mut label = "";
    loop {
        let request = request_of(prepared, &mut wire, cancel)?;
        unchecked |= request.certificates == Certificates::Ignore;
        trace.begin(label, &wire.method, wire.url.full().masked());
        let headers = request.headers.len();
        let mut response = transport
            .send(&request, cancel, &mut |phase| {
                trace.phase(phase, headers);
                progress(Progress::Phase(phase))
            })
            .map_err(Failure::Http)?;
        trace.head(response.head());
        let status = response.head().status;
        // every hop's cookies count, before the next hop asks the jar
        let stored = header_values(response.as_ref(), "Set-Cookie");
        if prepared.jar.is_some() {
            trace.cookies(stored.len());
        }
        for value in stored {
            if let Some(jar) = &prepared.jar {
                jar.store(&wire.url, &value);
            }
            set_cookies.push((wire.url.origin(), value));
        }
        if status == 401 {
            let challenges = header_values(response.as_ref(), "WWW-Authenticate");
            let challenges: Vec<&str> = challenges.iter().map(String::as_str).collect();
            // nothing more is sent with a guessable one; only Digest needs one
            let digest_asked = challenges
                .iter()
                .any(|challenge| challenge.to_ascii_lowercase().contains("digest"));
            let random = if digest_asked {
                adapters::secret_random().ok_or(Failure::NoRandom)?
            } else {
                Default::default()
            };
            let cnonce = digest::cnonce(random);
            match digest.retry(&wire, &challenges, &cnonce) {
                Ok(Some(next)) => {
                    chain.push(Hop {
                        status,
                        method: wire.method.clone(),
                        url: wire.url.full().masked(),
                        secrets_dropped: false,
                    });
                    trace.note("Digest sign-in asked for");
                    trace.end_exchange();
                    label = "Digest, second try";
                    wire = next;
                    continue;
                }
                Ok(None) => {}
                Err(error) => unanswered = Some(error.to_string()),
            }
        }
        let mut note = None;
        let mut following = None;
        let mut question = false;
        if prepared.follow {
            let location = header_values(response.as_ref(), "Location")
                .into_iter()
                .next();
            let next = redirect::follow(&wire, status, location.as_deref(), chain.len(), &cookies)
                .map_err(|_| Failure::Redirects)?;
            following = next;
            // the token is a secret of its own: a new host is asked about it
            let mut token_added = false;
            if let (Some(next), Some((tokens, key))) = (&mut following, &prepared.token) {
                let had = next.wire.has_header("Authorization");
                oauth::authorize(&mut next.wire, tokens, key).map_err(|_| Failure::Crashed)?;
                token_added = !had;
            }
            // the user allowed a file for one request to one server
            question = following.as_ref().is_some_and(|next| {
                next.cross_origin
                    && (token_added
                        || next.asks_about_body
                        || next.wire.url.full().has_secret()
                        || next.asks_about_url
                        || sends_file(&next.wire.body))
            });
        }
        let hop = |next: &redirect::Redirect, wire: &Wire| Hop {
            status,
            method: wire.method.clone(),
            url: wire.url.full().masked(),
            secrets_dropped: next.secrets_dropped,
        };
        if let Some(next) = following.take_if(|_| !question) {
            chain.push(hop(&next, &wire));
            wire = next.wire;
            trace.note(format!("Redirect to {}", wire.url.full().masked()));
            trace.end_exchange();
            label = "Redirect";
            continue;
        }
        // read before the question: the server may not wait for the answer
        let (received, stream_note) = if following.is_none() && is_event_stream(response.as_ref()) {
            read_stream(response.as_mut(), settings)?
        } else {
            let read = read(response.as_mut(), &wire.method, settings, progress)?;
            (read, None)
        };
        if let Some(next) = following {
            trace.end_exchange();
            if !cancel.is_cancelled() && approve(&next.wire) {
                chain.push(hop(&next, &wire));
                wire = next.wire;
                trace.note(format!("Redirect to {}", wire.url.full().masked()));
                label = "Redirect";
                continue;
            }
            note = Some(NOT_SENT_ON.to_owned());
        }
        // `Stop` cancels too, and keeps what arrived
        if cancel.is_cancelled() && stream_note.is_none() {
            return Err(Failure::Http(HttpError {
                kind: tt_win::http::HttpErrorKind::Cancelled,
                code: None,
            }));
        }
        let mut notes: Vec<String> = note
            .into_iter()
            .chain(stream_note)
            .chain(unanswered.take())
            .collect();
        if let Some(error) = &received.broken {
            notes.push(error.to_string());
        }
        if let Some((got, expected)) = received.truncated {
            notes.push(format!(
                "The response is incomplete ({got} of {expected} bytes)."
            ));
        }
        if status == 407 {
            notes.push("TinyToys can't sign in to proxies.".to_owned());
        }
        trace.body(response.received(), received.body.len());
        let head = response.head();
        let decoded = received.broken.is_none();
        let mut outcome = Outcome {
            status,
            reason: decode::header_text(&head.reason),
            version: head.version,
            headers: head
                .headers
                .iter()
                .map(|(n, v)| (decode::header_text(n), decode::header_text(v)))
                .collect(),
            truncated: received.truncated.is_some(),
            body: received.body,
            notes,
            elapsed: started.elapsed(),
            sent: sent_of(prepared, &wire, head.version),
            chain,
            unchecked,
            secrets: wire.secrets.clone(),
            origin: wire.url.origin(),
            captured: Vec::new(),
        };
        outcome.captured = captures(prepared, &outcome, &set_cookies, decoded);
        return Ok(outcome);
    }
}
