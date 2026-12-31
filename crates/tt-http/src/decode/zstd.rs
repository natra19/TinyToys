//! `zstd` (RFC 8878). The frame is cut into whole blocks here, and each is handed to the
//! decoder once it has arrived.

use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use std::io::Read;

use super::{DecodeError, PIECE, Sink, Stage};

/// The window a `zstd` content coding may ask for (RFC 9659).
const MAX_WINDOW: u64 = 8 * 1024 * 1024;
const MAX_BLOCK: usize = 128 * 1024;
const MAGIC: u32 = 0xFD2F_B528;

enum State {
    FrameStart,
    Blocks {
        checksum: bool,
    },
    /// Bytes of a skippable frame still to drop.
    Skip(u32),
}

pub(super) struct Zstd {
    name: String,
    decoder: FrameDecoder,
    state: State,
    pending: Vec<u8>,
}

impl Zstd {
    pub(super) fn new(name: String) -> Self {
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(MAX_WINDOW);
        Self {
            name,
            decoder,
            state: State::FrameStart,
            pending: Vec::new(),
        }
    }

    fn broken(&self) -> DecodeError {
        DecodeError::Broken(self.name.clone())
    }

    /// Handles the next whole item at the start of `input` and returns its length, or `None`
    /// while it is incomplete.
    fn step(&mut self, input: &[u8], out: &mut Sink) -> Result<Option<usize>, DecodeError> {
        match self.state {
            State::FrameStart => self.frame_start(input),
            State::Blocks { checksum } => self.block(input, checksum, out),
            State::Skip(left) => {
                let taken = u32::try_from(input.len()).unwrap_or(u32::MAX).min(left);
                self.state = match left - taken {
                    0 => State::FrameStart,
                    left => State::Skip(left),
                };
                Ok((taken > 0).then_some(taken as usize))
            }
        }
    }

    fn frame_start(&mut self, input: &[u8]) -> Result<Option<usize>, DecodeError> {
        let Some(&[a, b, c, d, descriptor]) = input.first_chunk::<5>() else {
            return Ok(None);
        };
        let magic = u32::from_le_bytes([a, b, c, d]);
        if magic & 0xFFFF_FFF0 == 0x184D_2A50 {
            let Some(&[_, _, _, _, a, b, c, d]) = input.first_chunk::<8>() else {
                return Ok(None);
            };
            let length = u32::from_le_bytes([a, b, c, d]);
            if length > 0 {
                self.state = State::Skip(length);
            }
            return Ok(Some(8));
        }
        if magic != MAGIC {
            return Err(self.broken());
        }
        let single_segment = descriptor & 0x20 != 0;
        let dictionary = [0, 1, 2, 4][usize::from(descriptor & 3)];
        let content_size = match descriptor >> 6 {
            0 => usize::from(single_segment),
            1 => 2,
            2 => 4,
            _ => 8,
        };
        let length = 5 + usize::from(!single_segment) + dictionary + content_size;
        let Some(header) = input.get(..length) else {
            return Ok(None);
        };
        self.decoder.reset(header).map_err(|_| self.broken())?;
        self.state = State::Blocks {
            checksum: descriptor & 4 != 0,
        };
        Ok(Some(length))
    }

    fn block(
        &mut self,
        input: &[u8],
        checksum: bool,
        out: &mut Sink,
    ) -> Result<Option<usize>, DecodeError> {
        let Some(&[a, b, c]) = input.first_chunk::<3>() else {
            return Ok(None);
        };
        let header = u32::from_le_bytes([a, b, c, 0]);
        let last = header & 1 != 0;
        let size = (header >> 3) as usize;
        // A run of one byte states its length, not the bytes that follow.
        let content = if (header >> 1) & 3 == 1 { 1 } else { size };
        if size > MAX_BLOCK {
            return Err(self.broken());
        }
        let length = 3 + content + if last && checksum { 4 } else { 0 };
        let Some(block) = input.get(..length) else {
            return Ok(None);
        };
        self.decoder
            .decode_blocks(block, BlockDecodingStrategy::UptoBlocks(1))
            .map_err(|_| self.broken())?;
        self.drain(out)?;
        if last {
            let decoder = &self.decoder;
            if !decoder.is_finished()
                || (checksum
                    && decoder.get_checksum_from_data() != decoder.get_calculated_checksum())
            {
                return Err(self.broken());
            }
            self.state = State::FrameStart;
        }
        Ok(Some(length))
    }

    /// Hands on what the decoder no longer needs as its window.
    fn drain(&mut self, out: &mut Sink) -> Result<(), DecodeError> {
        let mut piece = [0; PIECE];
        loop {
            let read = self
                .decoder
                .read(&mut piece)
                .map_err(|_| DecodeError::Broken(self.name.clone()))?;
            if read == 0 {
                return Ok(());
            }
            out(&piece[..read])?;
        }
    }
}

impl Stage for Zstd {
    fn push(&mut self, input: &[u8], out: &mut Sink) -> Result<(), DecodeError> {
        let mut pending = std::mem::take(&mut self.pending);
        pending.extend_from_slice(input);
        let mut at = 0;
        while at < pending.len() {
            match self.step(&pending[at..], out)? {
                Some(used) => at += used,
                None => break,
            }
        }
        pending.drain(..at);
        self.pending = pending;
        Ok(())
    }

    fn finish(&mut self, _: &mut Sink) -> Result<(), DecodeError> {
        if !matches!(self.state, State::FrameStart) || !self.pending.is_empty() {
            return Err(self.broken());
        }
        Ok(())
    }
}
