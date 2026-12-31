//! QR codes in a picture. Nothing is opened and nothing is logged.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::Picture;

/// Most codes returned from one picture, and most candidates that are decoded for them.
pub const MAX_CODES: usize = 8;
const MAX_CANDIDATES: usize = 4 * MAX_CODES;
/// Larger pictures are reduced by a whole factor before the search.
const MAX_SEARCH_PIXELS: u64 = 16_000_000;
/// Longest address offered to open.
const MAX_LINK: usize = 2048;

/// One decoded code. `Debug` prints the length only, never the content.
#[derive(Clone, PartialEq, Eq)]
pub struct QrCode {
    text: String,
}

impl QrCode {
    /// The content, as text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The content when it may be offered as `Open link`: a plain `http` or `https` address.
    pub fn link(&self) -> Option<&str> {
        safe_link(&self.text)
    }
}

impl fmt::Debug for QrCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "QrCode({} bytes)", self.text.len())
    }
}

/// Characters that show nothing, look like a space or change the order of what is read.
fn hidden(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        || (c.is_whitespace() && !matches!(c, ' ' | '\n' | '\r' | '\t'))
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}'
            | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// `text` for showing: hidden characters are spelled out, such as `[U+202E]`.
pub fn visible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        match hidden(c) {
            true => shown.push_str(&format!("[U+{:04X}]", u32::from(c))),
            false => shown.push(c),
        }
    }
    shown
}

/// Whether the part between `://` and the path names a host that reads as what it is: ASCII
/// letters, digits, `-`, `.`, `_` or a bracketed IPv6 address, with an optional port. No user
/// name before it, which could pose as the host. International names are not offered.
fn plain_host(authority: &str) -> bool {
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let Some((host, after)) = rest.split_once(']') else {
                return false;
            };
            let address = |c: char| c.is_ascii_hexdigit() || matches!(c, ':' | '.');
            if !host.chars().all(address) || !(after.is_empty() || after.starts_with(':')) {
                return false;
            }
            (host, after.strip_prefix(':'))
        }
        None => {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            let name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
            if !host.chars().all(name) {
                return false;
            }
            (host, port)
        }
    };
    !host.is_empty() && port.is_none_or(|port| port.chars().all(|c| c.is_ascii_digit()))
}

/// `text` if it is an `http` or `https` address with a plain host and without spaces, control
/// or invisible characters, backslashes or characters that change the reading direction.
pub fn safe_link(text: &str) -> Option<&str> {
    let (scheme, rest) = text.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let odd = |c: char| hidden(c) || c.is_whitespace() || c == '\\';
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (web && plain_host(authority) && text.len() <= MAX_LINK && !text.contains(odd)).then_some(text)
}

/// The codes found, at most [`MAX_CODES`], without repeats. Codes that cannot be decoded or
/// do not hold UTF-8 text are left out. Takes a while on large pictures: not for the UI thread.
pub fn read(picture: &Picture) -> Vec<QrCode> {
    // The decoder asserts on some damaged input; a picture must not take the caller down.
    catch_unwind(AssertUnwindSafe(|| search(picture))).unwrap_or_default()
}

fn search(picture: &Picture) -> Vec<QrCode> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let pixels = u64::from(picture.width()) * u64::from(picture.height());
    let mut factor = 1;
    while pixels / (factor * factor) as u64 > MAX_SEARCH_PIXELS {
        factor += 1;
    }
    let (small_width, small_height) = (width / factor, height / factor);
    // Smaller than the smallest code.
    if small_width < 21 || small_height < 21 {
        return Vec::new();
    }
    let bgra = picture.bgra();
    let mut image =
        rqrr::PreparedImage::prepare_from_greyscale(small_width, small_height, |x, y| {
            let at = (y * factor * width + x * factor) * 4;
            grey(&bgra[at..at + 4])
        });
    let mut found: Vec<QrCode> = Vec::new();
    for grid in image.detect_grids().into_iter().take(MAX_CANDIDATES) {
        let decoded = catch_unwind(AssertUnwindSafe(|| grid.decode()));
        let Ok(Ok((_, text))) = decoded else { continue };
        let code = QrCode { text };
        if !code.text.is_empty() && !found.contains(&code) {
            found.push(code);
        }
        if found.len() == MAX_CODES {
            break;
        }
    }
    found
}

/// Brightness of one pixel over white, as the picture is shown.
fn grey(pixel: &[u8]) -> u8 {
    let [blue, green, red, alpha] = [pixel[0], pixel[1], pixel[2], pixel[3]].map(u32::from);
    let luma = (red * 77 + green * 150 + blue * 29) >> 8;
    ((luma * alpha + 255 * (255 - alpha)) / 255) as u8
}

#[cfg(test)]
mod tests;
