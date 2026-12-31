//! Captures: values taken out of a response into captured variables.
//!
//! What a server answers is used as it is: a captured value is never expanded, and it remembers
//! the server it came from (`Source::Server`). It is bound to that origin whether it is masked
//! ([`Value::Secret`]) or not ([`Value::Tracked`]); only a status code goes anywhere
//! ([`Value::Literal`]).

mod json;
mod path;

pub use path::{NotAPath, path_at};

use thiserror::Error;

use crate::assemble::Origin;
use crate::model::{Capture, CaptureKeep, CaptureSource};
use crate::vars::{Value, references};

/// The most bytes of one captured value.
pub const MAX_VALUE: usize = 64 * 1024;

/// The response a Send ended with.
pub struct Response<'a> {
    /// Where the final response came from, after redirects.
    pub origin: &'a Origin,
    pub status: u16,
    pub headers: &'a [(String, String)],
    /// Every `Set-Cookie` of the chain, in order.
    /// `Set-Cookie` of every hop, each with the origin that sent it.
    pub set_cookies: &'a [(Origin, String)],
    /// The body as text; `None` for binary data or one too large to read.
    pub body: Option<&'a str>,
    /// Fewer bytes arrived than announced: nothing is captured.
    pub truncated: bool,
}

/// A new value of a captured variable. `Debug` hides the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Captured {
    pub variable: String,
    pub value: String,
    pub secret: bool,
    /// The status code: the one value that may go to any host without a question.
    pub status: bool,
    /// The source as the row writes it, such as `$.access_token`.
    pub from: String,
    pub keep: CaptureKeep,
    /// The server that sent it, for `Source::Server`.
    pub origin: Origin,
}

impl Captured {
    pub fn to_value(&self) -> Value {
        if self.secret {
            Value::Secret(self.value.clone())
        } else if self.status {
            Value::Literal(self.value.clone())
        } else {
            Value::Tracked(self.value.clone())
        }
    }
}

impl std::fmt::Debug for Captured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Captured({})", self.variable)
    }
}

/// Why a row captured nothing; the old value stays. No variant holds response content.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CaptureError {
    #[error(transparent)]
    Path(#[from] NotAPath),
    #[error("Not captured: {0} is not in the response.")]
    Missing(String),
    #[error("Not captured: the response is not JSON.")]
    NotJson,
    #[error("Not captured: {0} is larger than 64 KB.")]
    TooLarge(String),
    #[error("Not captured: the variable name is not valid.")]
    Name,
}

/// One result per row, in order. A truncated response gives none.
pub fn capture(rows: &[Capture], response: &Response) -> Vec<Result<Captured, CaptureError>> {
    if response.truncated {
        return Vec::new();
    }
    let json = response.body.map(json::Document::new);
    rows.iter()
        .map(|row| {
            // The name must be usable as `{{name}}`, and not be a dynamic one.
            let braced = format!("{{{{{}}}}}", row.variable);
            let usable = !row.variable.starts_with('$')
                && references(&braced)
                    .first()
                    .is_some_and(|found| found.name == row.variable);
            if !usable {
                return Err(CaptureError::Name);
            }
            let (value, origin) = take(row, response, json.as_ref())?;
            if value.len() > MAX_VALUE {
                return Err(CaptureError::TooLarge(source_name(row)));
            }
            Ok(Captured {
                variable: row.variable.clone(),
                value,
                secret: row.secret || is_credential_source(row),
                status: row.from == CaptureSource::Status,
                keep: row.keep,
                from: from_name(row),
                origin: origin.clone(),
            })
        })
        .collect()
}

/// The source as the row writes it, for the question about the value.
fn from_name(row: &Capture) -> String {
    match row.from {
        CaptureSource::Status => "status".to_owned(),
        CaptureSource::Header => format!("header {}", row.path),
        CaptureSource::Cookie => format!("cookie {}", row.path),
        CaptureSource::Json => row.path.clone(),
    }
}

fn source_name(row: &Capture) -> String {
    match row.from {
        CaptureSource::Status => "status".to_owned(),
        _ => row.path.clone(),
    }
}

/// Cookies and credential headers are secrets whether or not the box is ticked.
fn is_credential_source(row: &Capture) -> bool {
    match row.from {
        CaptureSource::Cookie => true,
        CaptureSource::Header => {
            crate::assemble::is_credential(&row.path) || row.path.eq_ignore_ascii_case("set-cookie")
        }
        CaptureSource::Status | CaptureSource::Json => false,
    }
}

/// The value of a row and the server that sent it: for a cookie, the hop that set it.
fn take<'a>(
    row: &Capture,
    response: &'a Response,
    json: Option<&json::Document>,
) -> Result<(String, &'a Origin), CaptureError> {
    let missing = || CaptureError::Missing(source_name(row));
    let value = match row.from {
        CaptureSource::Status => Ok(response.status.to_string()),
        CaptureSource::Header => response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&row.path))
            .map(|(_, value)| value.clone())
            .ok_or_else(missing),
        CaptureSource::Cookie => {
            return response
                .set_cookies
                .iter()
                .rev()
                .filter_map(|(origin, header)| {
                    crate::cookies::name_value(header).map(|cookie| (cookie, origin))
                })
                .find(|((name, _), _)| *name == row.path)
                .map(|((_, value), origin)| (value.to_owned(), origin))
                .ok_or_else(missing);
        }
        CaptureSource::Json => {
            let steps = path::parse(&row.path)?;
            let document = json.ok_or_else(missing)?;
            if !document.is_valid() {
                return Err(CaptureError::NotJson);
            }
            document.value(&steps, MAX_VALUE).ok_or_else(missing)
        }
    };
    Ok((value?, response.origin))
}

#[cfg(test)]
mod tests;
