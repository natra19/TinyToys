//! `br` (RFC 7932).

use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};

use super::{DecodeError, PIECE, Sink, Stage};

pub(super) struct Brotli {
    name: String,
    state: Box<BrotliState<StandardAlloc, StandardAlloc, StandardAlloc>>,
    total_out: usize,
    started: bool,
    done: bool,
}

impl Brotli {
    pub(super) fn new(name: String) -> Self {
        let alloc = StandardAlloc::default;
        Self {
            name,
            state: Box::new(BrotliState::new(alloc(), alloc(), alloc())),
            total_out: 0,
            started: false,
            done: false,
        }
    }

    fn broken(&self) -> DecodeError {
        DecodeError::Broken(self.name.clone())
    }
}

impl Stage for Brotli {
    fn push(&mut self, input: &[u8], out: &mut Sink) -> Result<(), DecodeError> {
        if input.is_empty() {
            return Ok(());
        }
        // Bytes after the end of the stream.
        if self.done {
            return Err(self.broken());
        }
        self.started = true;
        let mut piece = [0; PIECE];
        let mut available_in = input.len();
        let mut read = 0;
        loop {
            let mut available_out = piece.len();
            let mut written = 0;
            let result = BrotliDecompressStream(
                &mut available_in,
                &mut read,
                input,
                &mut available_out,
                &mut written,
                &mut piece,
                &mut self.total_out,
                &mut self.state,
            );
            if written > 0 {
                out(&piece[..written])?;
            }
            match result {
                BrotliResult::NeedsMoreOutput => {}
                BrotliResult::NeedsMoreInput => return Ok(()),
                BrotliResult::ResultSuccess if available_in == 0 => {
                    self.done = true;
                    return Ok(());
                }
                BrotliResult::ResultSuccess | BrotliResult::ResultFailure => {
                    return Err(self.broken());
                }
            }
        }
    }

    fn finish(&mut self, _: &mut Sink) -> Result<(), DecodeError> {
        if self.started && !self.done {
            return Err(self.broken());
        }
        Ok(())
    }
}
