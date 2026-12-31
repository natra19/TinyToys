//! Copy and paste without line breaks.

use super::{ConvertError, MAX_TEXT_BYTES};

#[cfg(test)]
mod tests;

const SOFT_HYPHEN: char = '\u{00AD}';

/// Joins the lines of each paragraph. Blank lines separate paragraphs and one of them is kept.
/// The kept break is CRLF if the input uses CRLF, else LF. Fails with
/// [`ConvertError::TooLarge`] if the input or the result is over [`MAX_TEXT_BYTES`].
pub fn remove_line_breaks(text: &str) -> Result<String, ConvertError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len());
    let mut paragraph_break = false;
    for line in split_lines(text) {
        let line = line.trim();
        if line.is_empty() {
            paragraph_break = true;
            continue;
        }
        if !out.is_empty() {
            if paragraph_break {
                trim_soft_hyphen(&mut out);
                out.push_str(newline);
                out.push_str(newline);
            } else {
                join(&mut out, line);
            }
        }
        paragraph_break = false;
        out.push_str(line);
    }
    trim_soft_hyphen(&mut out);
    // LF breaks in a mostly-LF text with some CRLF can grow.
    if out.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    Ok(out)
}

/// Lines separated by CRLF, LF or CR. A final line break gives a final empty line.
pub(crate) fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .flat_map(|part| part.strip_suffix('\r').unwrap_or(part).split('\r'))
}

fn trim_soft_hyphen(out: &mut String) {
    if out.ends_with(SOFT_HYPHEN) {
        out.pop();
    }
}

/// Appends what goes between `out` and the next line.
fn join(out: &mut String, next: &str) {
    if out.ends_with(SOFT_HYPHEN) {
        out.pop();
        return;
    }
    let (Some(last), Some(first)) = (out.chars().next_back(), next.chars().next()) else {
        return;
    };
    let hyphenated = matches!(last, '-' | '\u{2010}')
        && first.is_alphabetic()
        && ends_with_letter(&out[..out.len() - last.len_utf8()]);
    if !(hyphenated || is_chinese_or_japanese(last) && is_chinese_or_japanese(first)) {
        out.push(' ');
    }
}

/// Looks past combining marks, so that decomposed letters count as letters.
fn ends_with_letter(text: &str) -> bool {
    text.chars()
        .rev()
        .find(|c| !unicode_normalization::char::is_combining_mark(*c))
        .is_some_and(char::is_alphabetic)
}

/// Han, kana, and the CJK punctuation and fullwidth forms used with them. Not Hangul, which
/// separates words with spaces.
fn is_chinese_or_japanese(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{2FDF}'
            | '\u{3000}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{3200}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FF9F}'
            | '\u{FFE0}'..='\u{FFEF}'
            | '\u{20000}'..='\u{3FFFF}'
    )
}
