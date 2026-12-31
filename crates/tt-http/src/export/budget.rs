//! How much an export may write, counted while it is built, and whether it is still wanted.

use std::io;

use serde_json::Value;
use thiserror::Error;

use crate::model::{Body, FieldValue, Request, Row};

/// Bytes of all files of one export.
pub const MAX_OUTPUT: usize = 64 * 1024 * 1024;
/// What a row costs in memory besides its text.
const ROW: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ExportError {
    #[error("the export would be larger than 64 MB")]
    TooLarge,
    #[error("the export was cancelled")]
    Cancelled,
}

pub(super) struct Budget<'a> {
    cancelled: &'a dyn Fn() -> bool,
    /// Text taken into the export so far.
    taken: usize,
    /// Bytes of the finished files.
    written: usize,
}

impl<'a> Budget<'a> {
    pub fn new(cancelled: &'a dyn Fn() -> bool) -> Self {
        Self {
            cancelled,
            taken: 0,
            written: 0,
        }
    }

    pub fn wanted(&self) -> Result<(), ExportError> {
        if (self.cancelled)() {
            Err(ExportError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Call before the bytes are copied.
    pub fn take(&mut self, bytes: usize) -> Result<(), ExportError> {
        self.wanted()?;
        self.taken = self.taken.saturating_add(bytes);
        if self.taken > MAX_OUTPUT {
            Err(ExportError::TooLarge)
        } else {
            Ok(())
        }
    }

    /// The pretty text of a file, stopped where the limit is reached.
    pub fn json(&mut self, value: &Value) -> Result<Vec<u8>, ExportError> {
        self.wanted()?;
        let mut out = Capped {
            bytes: Vec::new(),
            room: MAX_OUTPUT - self.written,
        };
        // A `Value` always serialises: only the limit can stop it.
        serde_json::to_writer_pretty(&mut out, value).map_err(|_| ExportError::TooLarge)?;
        self.written += out.bytes.len();
        Ok(out.bytes)
    }
}

struct Capped {
    bytes: Vec<u8>,
    room: usize,
}

impl io::Write for Capped {
    fn write(&mut self, more: &[u8]) -> io::Result<usize> {
        if self.bytes.len() + more.len() > self.room {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(more);
        Ok(more.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn row_bytes(row: &Row) -> usize {
    row.name.len() + row.value.len() + ROW
}

fn body_bytes(body: &Body) -> usize {
    match body {
        Body::None => 0,
        Body::Json(text) | Body::Text(text) | Body::Xml(text) => text.text.len(),
        Body::Form(fields) | Body::Multipart(fields) => fields
            .iter()
            .map(|field| {
                let value = match &field.value {
                    FieldValue::Text(text) | FieldValue::File(text) => text.len(),
                };
                let kind = field.content_type.as_ref().map_or(0, String::len);
                field.name.len() + value + kind + ROW
            })
            .sum(),
        Body::File { file, .. } => file.len(),
        Body::Graphql { query, variables } => query.len() + variables.len(),
    }
}

/// A request without its headers.
pub(super) fn request_bytes(request: &Request) -> usize {
    let pairs = request.url.matches('&').count() + 1;
    let params: usize = request.params.iter().map(row_bytes).sum();
    request.name.len()
        + request.url.len()
        + pairs * ROW
        + params
        + request.description.len()
        + body_bytes(&request.body)
        + 4 * ROW
}
