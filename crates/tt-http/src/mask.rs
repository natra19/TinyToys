//! Hiding secrets in what is shown, stored in history or copied.
//!
//! Two tools: [`Marked`] remembers which parts of a text came from a secret, through every
//! transformation on the way to the wire, and [`Secrets`] finds known secret values, also
//! encoded, in text that came from elsewhere (a `Location` header, a server's message).

mod history;
mod sent;

pub use history::for_history;
pub use sent::{Sent, sent};

use std::fmt;
use std::ops::Range;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

/// What stands in the place of a secret.
pub const MASK: &str = "••••••••";

/// Headers whose whole value is a credential. One list for what import moves to the secret
/// store, history and Copy as cURL mask, and a redirect to another host drops.
pub const CREDENTIAL_HEADERS: [&str; 10] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "x-api-key",
    "api-key",
    "x-auth-token",
    "x-goog-api-key",
    "private-token",
    "x-amz-security-token",
    "ocp-apim-subscription-key",
];

/// Whether `name` is one of [`CREDENTIAL_HEADERS`], in any case.
pub fn is_credential_header(name: &str) -> bool {
    let name = name.trim();
    CREDENTIAL_HEADERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// Text that knows which of its parts are secret. `Debug` never prints them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Marked {
    text: String,
    /// Byte ranges of secret parts: sorted, not touching each other.
    secret: Vec<Range<usize>>,
}

impl Marked {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            secret: Vec::new(),
        }
    }

    /// The whole text is secret.
    pub fn secret(text: impl Into<String>) -> Self {
        let mut marked = Self::plain(text);
        marked.mark_all();
        marked
    }

    /// The real text, secrets included: for the wire, never for display, logs or errors.
    pub fn expose(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn has_secret(&self) -> bool {
        !self.secret.is_empty()
    }

    /// The text with every secret part replaced by [`MASK`].
    pub fn masked(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut done = 0;
        for span in &self.secret {
            out.push_str(&self.text[done..span.start]);
            out.push_str(MASK);
            done = span.end;
        }
        out.push_str(&self.text[done..]);
        out
    }

    pub fn push_str(&mut self, plain: &str) {
        self.text.push_str(plain);
    }

    pub fn push(&mut self, other: &Marked) {
        let offset = self.text.len();
        self.text.push_str(&other.text);
        for span in &other.secret {
            self.add_span(offset + span.start..offset + span.end);
        }
    }

    pub(crate) fn mark_all(&mut self) {
        self.secret.clear();
        if !self.text.is_empty() {
            self.secret.push(0..self.text.len());
        }
    }

    /// Spans must come in order of their start.
    fn add_span(&mut self, span: Range<usize>) {
        if span.is_empty() {
            return;
        }
        match self.secret.last_mut() {
            Some(last) if last.end >= span.start => last.end = last.end.max(span.end),
            _ => self.secret.push(span),
        }
    }

    /// Cuts `self.text[range]` out; the range must be on character boundaries.
    pub(crate) fn slice(&self, range: Range<usize>) -> Marked {
        let mut out = Marked::plain(&self.text[range.clone()]);
        for span in &self.secret {
            let start = span.start.max(range.start);
            let end = span.end.min(range.end);
            if start < end {
                out.add_span(start - range.start..end - range.start);
            }
        }
        out
    }

    /// Rewrites the text piece by piece, so the secret parts stay known. `encode` must be a
    /// character-wise transformation: encoding two pieces must equal encoding them joined.
    pub(crate) fn map(&self, encode: impl Fn(&str) -> String) -> Marked {
        let mut out = Marked::default();
        let mut done = 0;
        for span in &self.secret {
            out.push_str(&encode(&self.text[done..span.start]));
            out.push(&Marked::secret(encode(&self.text[span.clone()])));
            done = span.end;
        }
        out.push_str(&encode(&self.text[done..]));
        out
    }

    /// The secret parts.
    pub(crate) fn secret_parts(&self) -> impl Iterator<Item = &str> {
        self.secret.iter().map(|span| &self.text[span.clone()])
    }
}

impl fmt::Debug for Marked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.masked(), f)
    }
}

/// The secret values of one request and the forms they can take on their way back.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    forms: Vec<String>,
}

impl Secrets {
    /// Registers a secret value with its percent-encoded, form-encoded, JSON and Base64 forms.
    pub fn add(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        let strict = percent(value, |b| !is_unreserved(b));
        let form = form_encode(value);
        let url = percent(value, needs_url_encoding);
        let query = percent(&url, |b| matches!(b, b'#' | b'&' | b'='));
        let json = serde_json::to_string(value)
            .map(|quoted| quoted[1..quoted.len() - 1].to_owned())
            .unwrap_or_default();
        for text in [strict, form, url, query] {
            self.insert(lower_hex(&text));
            self.insert(text);
        }
        for engine in [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD] {
            self.insert(engine.encode(value));
        }
        self.insert(json);
        self.insert(value.to_owned());
    }

    fn insert(&mut self, form: String) {
        if !form.is_empty() && !self.forms.contains(&form) {
            self.forms.push(form);
        }
    }

    /// Only the forms of at least `length` characters.
    pub(crate) fn at_least(&self, length: usize) -> Self {
        Self {
            forms: self
                .forms
                .iter()
                .filter(|form| form.chars().count() >= length)
                .cloned()
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    /// Marks every occurrence of a known secret in text that came from elsewhere.
    pub fn mark(&self, text: &str) -> Marked {
        let mut spans: Vec<Range<usize>> = Vec::new();
        for form in &self.forms {
            let mut from = 0;
            while let Some(found) = text[from..].find(form.as_str()) {
                let start = from + found;
                spans.push(start..start + form.len());
                // Occurrences may overlap each other.
                from = start + text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
        spans.sort_by_key(|span| span.start);
        let mut marked = Marked::plain(text);
        for span in spans {
            marked.add_span(span);
        }
        marked
    }

    /// `text` with every known secret replaced by [`MASK`].
    pub fn scrub(&self, text: &str) -> String {
        self.mark(text).masked()
    }
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secrets(..)")
    }
}

pub(crate) fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// What a URL can never carry as written: controls, space, non-ASCII and `"<>{}|^` and backtick.
pub(crate) fn needs_url_encoding(byte: u8) -> bool {
    !byte.is_ascii_graphic()
        || matches!(byte, b'"' | b'<' | b'>' | b'{' | b'}' | b'|' | b'^' | b'`')
}

/// Percent-encodes the UTF-8 bytes that `encode` picks. Multi-byte characters are either
/// wholly encoded or wholly kept, as long as `encode` treats all bytes above 127 alike.
pub(crate) fn percent(text: &str, encode: impl Fn(u8) -> bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if encode(byte) {
            out.extend([
                b'%',
                HEX[usize::from(byte >> 4)],
                HEX[usize::from(byte & 15)],
            ]);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `application/x-www-form-urlencoded`, as the WHATWG URL standard writes it.
pub(crate) fn form_encode(text: &str) -> String {
    let encoded = percent(text, |b| {
        !(b.is_ascii_alphanumeric() || matches!(b, b'*' | b'-' | b'.' | b'_' | b' '))
    });
    encoded.replace(' ', "+")
}

fn lower_hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut hex_left = 0;
    for c in text.chars() {
        if hex_left > 0 {
            hex_left -= 1;
            out.push(c.to_ascii_lowercase());
        } else {
            if c == '%' {
                hex_left = 2;
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests;
