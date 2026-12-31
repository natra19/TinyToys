//! An event stream: read until it ends, the user stops it or it gets too large. What arrived
//! is kept, and its last part is left where the window can look at it.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tt_http::decode::Decoder;
use tt_http::sse::Parser;
use tt_win::http::HttpErrorKind;

use super::exchange::Settings;
use super::transport::Incoming;
use crate::response::body::Bytes;
use crate::response::errors::Failure;

/// What the window shows of a stream.
const TAIL: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Live {
    /// The response is an event stream.
    pub(crate) streaming: bool,
    pub(crate) events: u64,
    /// The last part of what arrived.
    pub(crate) tail: Vec<u8>,
    /// Raised with every change.
    pub(crate) version: u64,
}

/// The `Stop` button and the view of one request.
#[derive(Clone, Default)]
pub(crate) struct Watch {
    pub(crate) stop: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
}

impl Watch {
    pub(crate) fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn add(&self, piece: &[u8], events: u64) {
        let mut live = self.live();
        live.tail.extend_from_slice(piece);
        if live.tail.len() > 2 * TAIL {
            let cut = live.tail.len() - TAIL;
            live.tail.drain(..cut);
        }
        live.events = events;
        live.version += 1;
    }

    /// The last megabyte, from the start of a line or a character.
    pub(crate) fn text(&self) -> String {
        let live = self.live();
        let mut from = live.tail.len().saturating_sub(TAIL);
        if from > 0
            && let Some(end) = live.tail[from..].iter().position(|b| *b == b'\n')
        {
            from += end + 1;
        }
        String::from_utf8_lossy(&live.tail[from..]).into_owned()
    }
}

pub(crate) struct Streamed {
    pub(crate) body: Bytes,
    pub(crate) events: u64,
    /// Why it ended, when the server did not end it.
    pub(crate) note: Option<String>,
}

/// `encodings`: the response's `Content-Encoding`; one that can't be decoded is shown raw.
pub(crate) fn read(
    response: &mut dyn Incoming,
    encodings: &[String],
    settings: &Settings,
) -> Result<Streamed, Failure> {
    let watch = &settings.watch;
    watch.live().streaming = true;
    let mut decoder = Decoder::new(encodings.iter().map(String::as_str), settings.limit).ok();
    let mut body = Bytes::default();
    let mut parser = Parser::new();
    let mut note = None;
    let mut failed = false;
    loop {
        if watch.stop.load(Ordering::Relaxed) {
            note = Some("Stopped.".to_owned());
            break;
        }
        let chunk = match response.chunk() {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) => {
                let stopped = watch.stop.load(Ordering::Relaxed);
                note = Some(match error.kind {
                    _ if stopped => "Stopped.".to_owned(),
                    HttpErrorKind::Cancelled => return Err(Failure::Http(error)),
                    _ => "The connection was lost.".to_owned(),
                });
                break;
            }
        };
        // checked and stored piece by piece: a small chunk may decode to very much
        let mut take = |piece: &[u8]| {
            if note.is_some() || failed {
                return;
            }
            if body.len() + piece.len() as u64 > settings.limit {
                note = Some("The stream was stopped at 256 MB.".to_owned());
                return;
            }
            let stored: io::Result<()> = body.push(piece, &settings.tmp);
            if stored.is_err() {
                failed = true;
                return;
            }
            let flood = parser.push(piece, &mut |_| {}).is_err();
            watch.add(piece, parser.events());
            if flood {
                note = Some("The stream holds too many events.".to_owned());
            }
        };
        let decoded = match &mut decoder {
            Some(active) => active.push(chunk, &mut take).is_ok(),
            None => {
                take(chunk);
                true
            }
        };
        if failed {
            return Err(Failure::Store);
        }
        if !decoded && note.is_none() {
            note = Some("The stream could not be decoded any further.".to_owned());
        }
        if note.is_some() {
            break;
        }
    }
    Ok(Streamed {
        body,
        events: parser.events(),
        note,
    })
}
