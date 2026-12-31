//! Reading the parts of a request body.

use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt;

use super::error::{HttpError, HttpErrorKind};
use super::request::{BodyPart, MAX_BODY};

/// Where a part of the body comes from. It is read by offset, so two sends of one request do
/// not share a file position.
#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Bytes(&'a [u8]),
    File(&'a File),
}

impl Source<'_> {
    /// Fills `buffer` with what starts at `offset`.
    pub(super) fn read_at(self, buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
        match self {
            Self::Bytes(bytes) => {
                let start = usize::try_from(offset).map_err(io::Error::other)?;
                let part = bytes.get(start..start + buffer.len());
                buffer.copy_from_slice(part.ok_or(io::ErrorKind::UnexpectedEof)?);
                Ok(())
            }
            Self::File(file) => {
                let mut filled = 0;
                while filled < buffer.len() {
                    match file.seek_read(&mut buffer[filled..], offset)? {
                        0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                        read => {
                            filled += read;
                            offset += read as u64;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

pub(super) fn body_lengths(body: &[BodyPart]) -> Result<Vec<u64>, HttpError> {
    let mut total = 0u64;
    let mut lengths = Vec::with_capacity(body.len());
    for part in body {
        let length = match part {
            BodyPart::Bytes(bytes) => bytes.len() as u64,
            BodyPart::File(file) => file.metadata().map_err(|_| HttpErrorKind::BodyFile)?.len(),
        };
        total = total.saturating_add(length);
        lengths.push(length);
    }
    if total > MAX_BODY {
        return Err(HttpErrorKind::BodyTooLarge.into());
    }
    Ok(lengths)
}
