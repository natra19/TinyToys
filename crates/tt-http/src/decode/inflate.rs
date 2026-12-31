//! `gzip` (RFC 1952, several members) and `deflate`, which servers send with the zlib wrapper
//! of RFC 1950 or as bare RFC 1951 data.

use flate2::{Crc, Decompress, FlushDecompress, Status};

use super::{DecodeError, PIECE, Sink, Stage};

/// Longest gzip header taken: the fixed part, extra field, name and comment.
const MAX_HEADER: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrapper {
    Gzip,
    Deflate,
}

enum State {
    /// Waiting for enough bytes to know how the data starts.
    Header,
    Body(Box<Decompress>),
    /// The checksum and length after a gzip member.
    Trailer,
    Done,
}

pub(super) struct Inflate {
    name: String,
    wrapper: Wrapper,
    state: State,
    /// Header or trailer bytes not yet complete.
    pending: Vec<u8>,
    crc: Crc,
}

impl Inflate {
    pub(super) fn gzip(name: String) -> Self {
        Self::new(name, Wrapper::Gzip)
    }

    pub(super) fn deflate(name: String) -> Self {
        Self::new(name, Wrapper::Deflate)
    }

    fn new(name: String, wrapper: Wrapper) -> Self {
        Self {
            name,
            wrapper,
            state: State::Header,
            pending: Vec::new(),
            crc: Crc::new(),
        }
    }

    fn broken(&self) -> DecodeError {
        DecodeError::Broken(self.name.clone())
    }

    /// Takes a gzip header from `input` and returns what follows it.
    fn gzip_start<'a>(&mut self, input: &'a [u8]) -> Result<&'a [u8], DecodeError> {
        let known = self.pending.len();
        let taken = input.len().min(MAX_HEADER - known);
        self.pending.extend_from_slice(&input[..taken]);
        match gzip_header(&self.pending).map_err(|()| self.broken())? {
            Some(length) => {
                self.pending.clear();
                self.crc = Crc::new();
                self.state = State::Body(Box::new(Decompress::new(false)));
                Ok(&input[length - known..])
            }
            None if self.pending.len() >= MAX_HEADER => Err(self.broken()),
            None => Ok(&[]),
        }
    }

    /// Tells zlib from bare deflate by the first two bytes; both kinds are then decompressed
    /// from the first byte.
    fn deflate_start<'a>(
        &mut self,
        input: &'a [u8],
        out: &mut Sink,
    ) -> Result<&'a [u8], DecodeError> {
        let mut start = self.pending.iter().chain(input).copied();
        let (Some(first), Some(second)) = (start.next(), start.next()) else {
            self.pending.extend_from_slice(input);
            return Ok(&[]);
        };
        let zlib = is_zlib(first, second);
        self.state = State::Body(Box::new(Decompress::new(zlib)));
        let held = std::mem::take(&mut self.pending);
        if !held.is_empty() {
            self.body(&held, out)?;
        }
        Ok(input)
    }

    /// Returns what follows the compressed data.
    fn body<'a>(&mut self, mut input: &'a [u8], out: &mut Sink) -> Result<&'a [u8], DecodeError> {
        let State::Body(decompress) = &mut self.state else {
            return Ok(input);
        };
        let mut piece = [0; PIECE];
        loop {
            let (read, written) = (decompress.total_in(), decompress.total_out());
            let status = decompress
                .decompress(input, &mut piece, FlushDecompress::None)
                .map_err(|_| DecodeError::Broken(self.name.clone()))?;
            let read = (decompress.total_in() - read) as usize;
            let written = (decompress.total_out() - written) as usize;
            input = &input[read..];
            if written > 0 {
                self.crc.update(&piece[..written]);
                out(&piece[..written])?;
            }
            if status == Status::StreamEnd {
                self.state = match self.wrapper {
                    Wrapper::Gzip => State::Trailer,
                    Wrapper::Deflate => State::Done,
                };
                return Ok(input);
            }
            // A full piece may leave more behind, even with all input read.
            if written < PIECE && (input.is_empty() || (read == 0 && written == 0)) {
                return Ok(input);
            }
        }
    }

    fn trailer<'a>(&mut self, input: &'a [u8]) -> Result<&'a [u8], DecodeError> {
        let taken = input.len().min(8 - self.pending.len());
        self.pending.extend_from_slice(&input[..taken]);
        if let Ok(trailer) = <[u8; 8]>::try_from(self.pending.as_slice()) {
            let [a, b, c, d, e, f, g, h] = trailer;
            if u32::from_le_bytes([a, b, c, d]) != self.crc.sum()
                || u32::from_le_bytes([e, f, g, h]) != self.crc.amount()
            {
                return Err(self.broken());
            }
            self.pending.clear();
            // Another member may follow.
            self.state = State::Done;
        }
        Ok(&input[taken..])
    }
}

impl Stage for Inflate {
    fn push(&mut self, mut input: &[u8], out: &mut Sink) -> Result<(), DecodeError> {
        while !input.is_empty() {
            input = match self.state {
                State::Header => match self.wrapper {
                    Wrapper::Gzip => self.gzip_start(input)?,
                    Wrapper::Deflate => self.deflate_start(input, out)?,
                },
                State::Body(_) => {
                    let rest = self.body(input, out)?;
                    if rest.len() == input.len() && matches!(self.state, State::Body(_)) {
                        return Err(self.broken());
                    }
                    rest
                }
                State::Trailer => self.trailer(input)?,
                State::Done => match self.wrapper {
                    Wrapper::Gzip => {
                        self.state = State::Header;
                        input
                    }
                    // Bytes after the end of the stream.
                    Wrapper::Deflate => return Err(self.broken()),
                },
            };
        }
        Ok(())
    }

    fn finish(&mut self, _: &mut Sink) -> Result<(), DecodeError> {
        // No bytes at all is an empty answer, not a broken one.
        match self.state {
            State::Done => Ok(()),
            State::Header if self.pending.is_empty() => Ok(()),
            _ => Err(self.broken()),
        }
    }
}

/// RFC 1950, 2.2: compression method 8, a window of at most 32 KiB and a check over both bytes.
fn is_zlib(method: u8, flags: u8) -> bool {
    method & 0x0f == 8 && method >> 4 <= 7 && u16::from_be_bytes([method, flags]).is_multiple_of(31)
}

/// The length of the header of a gzip member; `Ok(None)` while it is incomplete.
fn gzip_header(bytes: &[u8]) -> Result<Option<usize>, ()> {
    const HEADER_CRC: u8 = 2;
    const EXTRA: u8 = 4;
    const NAME: u8 = 8;
    const COMMENT: u8 = 16;
    let magic = [0x1f, 0x8b, 8];
    if bytes.iter().zip(magic).any(|(&got, want)| got != want) {
        return Err(());
    }
    let Some(&flags) = bytes.get(3) else {
        return Ok(None);
    };
    if flags & 0xe0 != 0 {
        return Err(());
    }
    let mut at = 10;
    if flags & EXTRA != 0 {
        let Some(&[low, high]) = bytes.get(at..at + 2) else {
            return Ok(None);
        };
        at += 2 + usize::from(u16::from_le_bytes([low, high]));
    }
    for flag in [NAME, COMMENT] {
        if flags & flag != 0 {
            match bytes
                .get(at..)
                .and_then(|rest| rest.iter().position(|&b| b == 0))
            {
                Some(end) => at += end + 1,
                None => return Ok(None),
            }
        }
    }
    if flags & HEADER_CRC != 0 {
        at += 2;
    }
    Ok((bytes.len() >= at).then_some(at))
}
