//! Content decoding of responses, truncation and text charsets.
//!
//! Decoding is done here and not by WinHTTP, which cannot read zlib `deflate`, `br` or `zstd`
//! and reports a cut-off answer as a success.

mod brotli;
mod inflate;
mod text;
mod zstd;

pub use text::{Text, header_text, text};

use thiserror::Error;

/// The largest response the client takes, counted after decoding.
pub const MAX_DECODED: u64 = 256 * 1024 * 1024;
/// More layers than any server applies.
const MAX_LAYERS: usize = 5;
/// The size of the pieces handed on.
const PIECE: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DecodeError {
    /// Unknown encoding, broken or cut-off data: show the bytes as received.
    #[error("Couldn't decode \"{0}\". Shown as received.")]
    Broken(String),
    #[error("Response too large to show")]
    TooLarge,
}

type Sink<'a> = dyn FnMut(&[u8]) -> Result<(), DecodeError> + 'a;

/// One encoding being undone, fed piece by piece.
trait Stage: Send {
    fn push(&mut self, input: &[u8], out: &mut Sink) -> Result<(), DecodeError>;
    /// The input has ended: fails if the data has not.
    fn finish(&mut self, out: &mut Sink) -> Result<(), DecodeError>;
}

struct Layer {
    stage: Box<dyn Stage>,
    produced: u64,
}

/// Undoes the `Content-Encoding` of a response as it arrives. Every layer is held to the
/// limit, so a compression bomb stops early wherever it sits.
pub struct Decoder {
    layers: Vec<Layer>,
    limit: u64,
    failed: Option<DecodeError>,
}

impl Decoder {
    /// `headers` are the values of every `Content-Encoding` header, in order.
    pub fn new<'a>(
        headers: impl IntoIterator<Item = &'a str>,
        limit: u64,
    ) -> Result<Self, DecodeError> {
        let names: Vec<String> = headers
            .into_iter()
            .flat_map(|value| value.split(','))
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty() && name != "identity")
            .collect();
        if names.len() > MAX_LAYERS {
            return Err(DecodeError::Broken(names.join(", ")));
        }
        // The last one applied is undone first.
        let layers = names
            .into_iter()
            .rev()
            .map(|name| {
                let stage: Box<dyn Stage> = match name.as_str() {
                    "gzip" | "x-gzip" => Box::new(inflate::Inflate::gzip(name)),
                    "deflate" => Box::new(inflate::Inflate::deflate(name)),
                    "br" => Box::new(brotli::Brotli::new(name)),
                    "zstd" => Box::new(zstd::Zstd::new(name)),
                    _ => return Err(DecodeError::Broken(name)),
                };
                Ok(Layer { stage, produced: 0 })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            layers,
            limit,
            failed: None,
        })
    }

    /// Feeds bytes as received; `sink` gets the decoded ones. After an error every call fails.
    pub fn push(&mut self, input: &[u8], sink: &mut dyn FnMut(&[u8])) -> Result<(), DecodeError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = if self.layers.is_empty() {
            // Not encoded: only the limit applies.
            match self.limit.checked_sub(input.len() as u64) {
                Some(left) => {
                    self.limit = left;
                    sink(input);
                    Ok(())
                }
                None => Err(DecodeError::TooLarge),
            }
        } else {
            feed(&mut self.layers, self.limit, input, sink)
        };
        self.remember(result)
    }

    /// Call when the response has ended; an error means the data had not.
    pub fn finish(&mut self, sink: &mut dyn FnMut(&[u8])) -> Result<(), DecodeError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = finish(&mut self.layers, self.limit, sink);
        self.remember(result)
    }

    fn remember(&mut self, result: Result<(), DecodeError>) -> Result<(), DecodeError> {
        self.failed = result.clone().err();
        result
    }
}

/// Counts what a layer produces and hands it to the next one.
fn pass_on(
    rest: &mut [Layer],
    produced: &mut u64,
    limit: u64,
    piece: &[u8],
    sink: &mut dyn FnMut(&[u8]),
) -> Result<(), DecodeError> {
    *produced += piece.len() as u64;
    if *produced > limit {
        return Err(DecodeError::TooLarge);
    }
    feed(rest, limit, piece, sink)
}

fn feed(
    layers: &mut [Layer],
    limit: u64,
    input: &[u8],
    sink: &mut dyn FnMut(&[u8]),
) -> Result<(), DecodeError> {
    let Some((first, rest)) = layers.split_first_mut() else {
        sink(input);
        return Ok(());
    };
    let produced = &mut first.produced;
    first.stage.push(input, &mut |piece| {
        pass_on(rest, produced, limit, piece, sink)
    })
}

fn finish(
    layers: &mut [Layer],
    limit: u64,
    sink: &mut dyn FnMut(&[u8]),
) -> Result<(), DecodeError> {
    let Some((first, rest)) = layers.split_first_mut() else {
        return Ok(());
    };
    let produced = &mut first.produced;
    first
        .stage
        .finish(&mut |piece| pass_on(rest, produced, limit, piece, sink))?;
    finish(rest, limit, sink)
}

/// `(received, expected)` when fewer bytes (as sent, before decoding) arrived than
/// `Content-Length` promised. Answers without a body are not checked.
pub fn truncated(
    method: &str,
    status: u16,
    content_length: Option<&str>,
    received: u64,
) -> Option<(u64, u64)> {
    if method.eq_ignore_ascii_case("HEAD") || matches!(status, 100..=199 | 204 | 304) {
        return None;
    }
    let expected: u64 = content_length?.split(',').next()?.trim().parse().ok()?;
    (received < expected).then_some((received, expected))
}

#[cfg(test)]
mod tests;
