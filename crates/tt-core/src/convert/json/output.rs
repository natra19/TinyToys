//! Indented JSON with a size cap; indentation alone can multiply the input.

use std::io::{self, Write};

use serde::Serialize;

use crate::convert::{ConvertError, MAX_TEXT_BYTES};

#[derive(Default)]
struct Capped {
    bytes: Vec<u8>,
    newlines: usize,
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.newlines += data.iter().filter(|b| **b == b'\n').count();
        // Every newline becomes CRLF at the end.
        if self.bytes.len() + data.len() + self.newlines > MAX_TEXT_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn pretty(value: &impl Serialize) -> Result<String, ConvertError> {
    let mut out = Capped::default();
    // Strings and string-keyed maps only, so the writer is the sole source of errors.
    serde_json::to_writer_pretty(&mut out, value).map_err(|_| ConvertError::TooLarge)?;
    let json = String::from_utf8(out.bytes).map_err(|_| ConvertError::TooComplex)?;
    Ok(crate::convert::crlf(&json))
}
