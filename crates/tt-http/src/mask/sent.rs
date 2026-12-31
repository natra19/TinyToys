//! What the `Sent` tab shows: built from what is handed to Windows, secrets masked.

use crate::assemble::{PartValue, Wire, WireBody};

/// The most of a request body that `Sent` shows.
const MAX_SENT_BODY: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub request_line: String,
    /// In the order given to Windows.
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub body_truncated: bool,
}

/// `file_bytes` is the size of a body sent from a file; the caller read it, this module does not.
/// `version` is the one the connection used, as `HTTP/2`. `Host` is added by Windows, so it is
/// shown first unless one was typed.
pub fn sent(wire: &Wire, version: &str, file_bytes: u64) -> Sent {
    let request_line = format!("{} {} {version}", wire.method, wire.url.target().masked());
    let host =
        (!wire.has_header("Host")).then(|| ("Host".to_owned(), wire.url.authority().masked()));
    let headers = host
        .into_iter()
        .chain(
            wire.headers
                .iter()
                .map(|header| (header.name.masked(), header.value.masked())),
        )
        .collect();
    let mut body = match &wire.body {
        WireBody::None => String::new(),
        WireBody::Text(text) => text.masked(),
        WireBody::File { path } => format!("<{}, {file_bytes} bytes>", file_name(&path.masked())),
        WireBody::Multipart(parts) => parts
            .iter()
            .map(|part| {
                let value = match &part.value {
                    PartValue::Text(text) => text.masked(),
                    PartValue::File(path) => format!("<{}>", file_name(&path.masked())),
                };
                format!("{}: {value}\n", part.name.masked())
            })
            .collect(),
    };
    let body_truncated = body.len() > MAX_SENT_BODY;
    if body_truncated {
        let mut end = MAX_SENT_BODY;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        body.truncate(end);
    }
    Sent {
        request_line,
        headers,
        body,
        body_truncated,
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
