//! The body as a stream: text from memory, files read as they are asked for.

use std::io::{self, Read};

use super::{Layout, Segment};

/// Yields exactly `Layout::length` bytes, or an error if a file is shorter than it was.
pub struct Reader<R> {
    segments: std::vec::IntoIter<Segment>,
    files: Vec<R>,
    current: Option<Segment>,
    /// Bytes of the current segment already given.
    done: u64,
}

impl Layout {
    /// `files` in the order of [`super::file_paths`], each at its start.
    pub fn reader<R: Read>(self, files: Vec<R>) -> Reader<R> {
        let mut segments = self.segments.into_iter();
        Reader {
            current: segments.next(),
            segments,
            files,
            done: 0,
        }
    }
}

impl<R: Read> Read for Reader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            let read = match &self.current {
                None => return Ok(0),
                Some(Segment::Bytes(bytes)) => {
                    let rest = usize::try_from(self.done)
                        .ok()
                        .and_then(|done| bytes.get(done..))
                        .unwrap_or_default();
                    let size = rest.len().min(buffer.len());
                    buffer[..size].copy_from_slice(&rest[..size]);
                    size
                }
                Some(Segment::File { index, length }) => {
                    let left = length.saturating_sub(self.done);
                    if left == 0 {
                        0
                    } else {
                        let size = usize::try_from(left)
                            .map_or(buffer.len(), |left| left.min(buffer.len()));
                        let file = self.files.get_mut(*index).ok_or(io::ErrorKind::NotFound)?;
                        match file.read(&mut buffer[..size])? {
                            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                            read => read,
                        }
                    }
                }
            };
            if read > 0 {
                self.done += read as u64;
                return Ok(read);
            }
            self.current = self.segments.next();
            self.done = 0;
        }
    }
}
