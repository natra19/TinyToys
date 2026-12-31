//! The `HTML Format` (CF_HTML) clipboard data: a text header with byte offsets, then the HTML.
//! Producers get offsets wrong, so every value is checked and there is always a fallback.

use std::fmt;

#[cfg(test)]
mod tests;

const START_MARKER: &[u8] = b"<!--StartFragment-->";
const END_MARKER: &[u8] = b"<!--EndFragment-->";

/// Parsed `HTML Format` data. `Debug` prints sizes only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CfHtml {
    /// The copied part.
    pub fragment: String,
    /// The whole HTML, with the context around the fragment.
    pub document: String,
}

#[derive(Default)]
struct Header {
    html: (Option<usize>, Option<usize>),
    fragment: (Option<usize>, Option<usize>),
    /// Length of the header in bytes; offsets must not point into it.
    len: usize,
}

impl CfHtml {
    /// Never fails: without a usable header the whole data is taken as HTML. Invalid UTF-8 is
    /// replaced.
    pub fn parse(data: &[u8]) -> Self {
        let end = data.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        let data = &data[..end];
        let header = parse_header(data);
        let body = &data[header.len..];
        let document = slice(data, header.html, header.len).unwrap_or(body);
        // The comment markers are more reliable than the offsets.
        let fragment = between_markers(body)
            .or_else(|| slice(data, header.fragment, header.len))
            .unwrap_or(document);
        CfHtml {
            fragment: String::from_utf8_lossy(fragment).into_owned(),
            document: String::from_utf8_lossy(document).into_owned(),
        }
    }
}

impl fmt::Debug for CfHtml {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CfHtml")
            .field("fragment_bytes", &self.fragment.len())
            .field("document_bytes", &self.document.len())
            .finish()
    }
}

/// Builds valid `HTML Format` data around an HTML fragment.
pub fn build_cf_html(fragment: &str) -> Vec<u8> {
    const PREFIX: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";
    let header = |start_html, end_html, start, end| {
        format!(
            "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\n\
             StartFragment:{start:010}\r\nEndFragment:{end:010}\r\n"
        )
    };
    // The numbers have a fixed width, so the header length does not depend on their values.
    let start_html = header(0, 0, 0, 0).len();
    let start = start_html + PREFIX.len();
    let end = start + fragment.len();
    let header = header(start_html, end + SUFFIX.len(), start, end);
    [&header, PREFIX, fragment, SUFFIX].concat().into_bytes()
}

fn parse_header(data: &[u8]) -> Header {
    let mut header = Header::default();
    let mut position = 0;
    loop {
        let rest = &data[position..];
        let line_len = rest
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n' | b'<'))
            .unwrap_or(rest.len());
        let line = &rest[..line_len];
        let Some(colon) = line.iter().position(|b| *b == b':') else {
            break;
        };
        let (key, value) = (&line[..colon], &line[colon + 1..]);
        if key.is_empty() || !key.iter().all(u8::is_ascii_alphabetic) {
            break;
        }
        let number = || std::str::from_utf8(value).ok()?.trim().parse().ok();
        match key {
            b"StartHTML" => header.html.0 = number(),
            b"EndHTML" => header.html.1 = number(),
            b"StartFragment" => header.fragment.0 = number(),
            b"EndFragment" => header.fragment.1 = number(),
            _ => {}
        }
        let breaks = rest[line_len..]
            .iter()
            .take_while(|b| matches!(b, b'\r' | b'\n'))
            .count();
        position += line_len + breaks;
    }
    header.len = position;
    header
}

/// The bytes between two header offsets, if they are in range, in order, outside the header and
/// on character boundaries. Negative numbers never parse, so they are rejected too.
fn slice(data: &[u8], range: (Option<usize>, Option<usize>), header: usize) -> Option<&[u8]> {
    let (start, end) = (range.0?, range.1?);
    let boundary = |i: usize| data.get(i).is_none_or(|b| b & 0xC0 != 0x80);
    if start < header || start > end || !boundary(start) || !boundary(end) {
        return None;
    }
    data.get(start..end)
}

fn between_markers(body: &[u8]) -> Option<&[u8]> {
    let start = body
        .windows(START_MARKER.len())
        .position(|w| w == START_MARKER)?
        + START_MARKER.len();
    let rest = &body[start..];
    let end = rest
        .windows(END_MARKER.len())
        .rposition(|w| w == END_MARKER)?;
    Some(&rest[..end])
}
