//! What `sqlformat` will cost, from one linear pass over its input, before it is called.
//!
//! - It recurses into nothing, but indents one level per `(` and `case`.
//! - At every token that starts with a letter or `$` it copies the next four whitespace separated
//!   words, so a long stretch without spaces takes quadratic time.
//! - Each such token also has a fixed price, which bounds long inputs of ordinary SQL.

use crate::guard::Estimate;
use crate::{Error, MAX_DEPTH};

/// Most bytes `sqlformat` may copy while looking for keywords, with [`PER_WORD`] added for each
/// place it looks from: about 3 to 4 s in a release build.
const MAX_LOOKAHEAD: u64 = 400_000_000;
/// The rest of the work at such a place, in copied bytes.
const PER_WORD: u64 = 350;
/// And of any other whitespace separated piece.
const PER_PIECE: u64 = 60;

pub(super) fn check(text: &str, width: usize) -> Result<(), Error> {
    depth(text, width)?;
    lookahead(text)
}

/// Errs on the deep side: every `(` and `case` counts, also where `sqlformat` sees none, while
/// `)` and `end` close a level only where it surely sees them.
fn depth(text: &str, width: usize) -> Result<(), Error> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut estimate = Estimate::default();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let previous = at.checked_sub(1).map(|i| bytes[i]);
        let rest = &bytes[at..];
        let mut length = 1;
        match byte {
            b'-' | b'#' if is_comment(rest, previous) => {
                length = rest
                    .iter()
                    .position(|&b| b == b'\n' || b == b'\r')
                    .unwrap_or(rest.len());
                estimate.boundary(depth + 1, width)?;
            }
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' | b';' => {}
            b if b.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            _ => {
                let inside = previous.is_some_and(|p| p.is_ascii_alphabetic() || p == b'_');
                if !inside && is_keyword(rest, b"case") {
                    depth += 1;
                    length = 4;
                } else if closes(previous) && is_keyword(rest, b"end") {
                    depth = depth.saturating_sub(1);
                    length = 3 + end_case(&rest[3..]);
                } else if inside && byte.is_ascii_alphanumeric() {
                    // one boundary per word
                    at += 1;
                    continue;
                }
            }
        }
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        estimate.boundary(depth + 1, width)?;
        at += length;
    }
    Ok(())
}

/// `--` or `#` that no operator before it can swallow.
fn is_comment(rest: &[u8], previous: Option<u8>) -> bool {
    let marker = rest.starts_with(b"#") || rest.starts_with(b"--");
    marker && !previous.is_some_and(|p| b"!<>=|:-~*&@^?#/%".contains(&p))
}

fn closes(previous: Option<u8>) -> bool {
    previous.is_none_or(|p| p.is_ascii_whitespace() || b"(),;".contains(&p))
}

/// `rest` starts with `word`, and the word ends there.
fn is_keyword(rest: &[u8], word: &[u8]) -> bool {
    rest.len() >= word.len()
        && rest[..word.len()].eq_ignore_ascii_case(word)
        && rest
            .get(word.len())
            .is_none_or(|b| b.is_ascii() && !b.is_ascii_alphanumeric() && *b != b'_')
}

/// The length of ` case` after `end`, which `sqlformat` reads as one closing word.
fn end_case(rest: &[u8]) -> usize {
    let space = rest.iter().take_while(|b| b.is_ascii_whitespace()).count();
    if space > 0 && is_keyword(&rest[space..], b"case") {
        space + 4
    } else {
        0
    }
}

fn lookahead(text: &str) -> Result<(), Error> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut total = 0_u64;
    for (index, word) in words.iter().enumerate() {
        let following: usize = words[index + 1..].iter().take(3).map(|w| w.len() + 1).sum();
        // Comments are read in one piece.
        if word.starts_with("--") {
            continue;
        }
        total += PER_PIECE;
        let mut inside = false;
        for (at, byte) in word.bytes().enumerate() {
            if !inside && (byte.is_ascii_alphabetic() || byte == b'$') {
                total += (word.len() - at + following) as u64 + PER_WORD;
            }
            inside = byte.is_ascii_alphanumeric() || byte == b'_';
        }
        if total > MAX_LOOKAHEAD {
            return Err(Error::SqlTooLarge);
        }
    }
    Ok(())
}
