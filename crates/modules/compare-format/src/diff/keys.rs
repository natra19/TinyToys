//! What two lines are compared by, and the line diff over those keys.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};

use super::{Block, DiffError, Options, Source, Whitespace, check};
use crate::text::LineEnding;

/// Lines between two looks at the cancel flag.
const CANCEL_STRIDE: usize = 4096;

/// One number per line; equal numbers mean equal lines under `options`.
pub(super) fn line_ids(
    sources: &[Source; 2],
    options: Options,
    cancel: &AtomicBool,
) -> Result<(Vec<u32>, Vec<u32>), DiffError> {
    let mut known = HashMap::new();
    let left = side_ids(&sources[0], options, cancel, &mut known)?;
    let right = side_ids(&sources[1], options, cancel, &mut known)?;
    Ok((left, right))
}

type Known<'a> = HashMap<(Cow<'a, str>, Option<LineEnding>), u32>;

fn side_ids<'a>(
    source: &'a Source,
    options: Options,
    cancel: &AtomicBool,
    known: &mut Known<'a>,
) -> Result<Vec<u32>, DiffError> {
    let mut ids = Vec::with_capacity(source.lines.len());
    for line in 0..source.lines.len() {
        if line % CANCEL_STRIDE == 0 {
            check(cancel)?;
        }
        let Some((range, ending)) = source.lines.line(&source.text, line) else {
            break;
        };
        let ending = ending.filter(|_| !options.ignore_line_endings);
        let next = known.len() as u32;
        let key = (key(&source.text[range], options), ending);
        ids.push(*known.entry(key).or_insert(next));
    }
    Ok(ids)
}

/// The comparison key of a line without its break.
pub(super) fn key(line: &str, options: Options) -> Cow<'_, str> {
    let key = match options.whitespace {
        Whitespace::Keep => Cow::Borrowed(line),
        Whitespace::Trailing => Cow::Borrowed(line.trim_end()),
        Whitespace::All => Cow::Owned(line.chars().filter(|c| !c.is_whitespace()).collect()),
    };
    if options.ignore_case {
        Cow::Owned(key.to_lowercase())
    } else {
        key
    }
}

/// Myers over the keys, with adjacent non-equal operations joined into one change.
pub(super) fn blocks(left: &[u32], right: &[u32], deadline: Instant) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for op in capture_diff_slices_deadline(Algorithm::Myers, left, right, Some(deadline)) {
        let changed = op.tag() != DiffTag::Equal;
        let (left, right) = (op.old_range(), op.new_range());
        match blocks.last_mut() {
            Some(last) if last.changed == changed => {
                last.left.end = left.end;
                last.right.end = right.end;
            }
            _ => blocks.push(Block {
                changed,
                left,
                right,
            }),
        }
    }
    blocks
}
