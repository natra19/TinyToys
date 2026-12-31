//! Line and word diff, and JSON compare.
//!
//! [`compare`] runs on a worker thread and gives a [`Comparison`]; [`RowList`] indexes its rows
//! for one view without copying any text.

mod json;
mod keys;
mod rows;
mod words;

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub use rows::{Row, RowKind, RowList};
pub use tt_core::settings::{DiffView, Whitespace};
pub use words::WordDiff;

use crate::text::{LineEnding, LineIndex};
use tt_format::{self as format, SyntaxError};

/// Lines of one side.
pub const MAX_LINES: usize = 200_000;
/// How long the line diff may search before it settles for an approximate result.
pub const DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);
/// Shown while [`Comparison::is_approximate`].
pub const APPROXIMATE: &str = "The files are very different. This result is approximate.";

/// What the comparison ignores. The original text is shown whatever is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub whitespace: Whitespace,
    pub ignore_case: bool,
    pub ignore_line_endings: bool,
    /// Compare both sides as JSON, ignoring key order.
    pub as_json: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            whitespace: Whitespace::Keep,
            ignore_case: false,
            ignore_line_endings: true,
            as_json: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl std::fmt::Display for Side {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Left => "Left",
            Self::Right => "Right",
        })
    }
}

/// Why there is no result. The messages are the ones shown to the user.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum DiffError {
    #[error("Add text on both sides to compare.")]
    BothEmpty,
    #[error("Too many lines to compare. The limit is 200,000.")]
    TooManyLines,
    /// Compare as JSON: that side does not parse. The reason may quote the input.
    #[error("{side} isn't valid JSON: {error}")]
    Json { side: Side, error: SyntaxError },
    /// Compare as JSON: a limit of the parser or of its output.
    #[error(transparent)]
    Format(format::Error),
    /// The job is outdated; nothing is shown.
    #[error("cancelled")]
    Cancelled,
}

/// One side as compared and shown.
#[derive(Debug)]
struct Source {
    text: Arc<String>,
    lines: LineIndex,
}

/// A run of equal lines, or one change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Block {
    changed: bool,
    left: Range<usize>,
    right: Range<usize>,
}

/// The result of comparing two texts.
#[derive(Debug)]
pub struct Comparison {
    sources: [Source; 2],
    blocks: Vec<Block>,
    options: Options,
    identical: bool,
    approximate: bool,
    /// Duplicate keys of the left and the right side, when compared as JSON.
    duplicate_keys: Option<(usize, usize)>,
}

/// Compares two texts. Give [`DEADLINE`] from now as `deadline`.
pub fn compare(
    left: Arc<String>,
    right: Arc<String>,
    options: Options,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Comparison, DiffError> {
    if left.is_empty() && right.is_empty() {
        return Err(DiffError::BothEmpty);
    }
    let identical = left == right;
    let (mut left, mut right, mut duplicate_keys) = (left, right, None);
    if options.as_json {
        let (first, left_keys) = json::canonical(&left, Side::Left, cancel)?;
        let (second, right_keys) = json::canonical(&right, Side::Right, cancel)?;
        (left, right) = (first, second);
        duplicate_keys = Some((left_keys, right_keys));
    }
    let sources = [source(left)?, source(right)?];
    let (ids_left, ids_right) = keys::line_ids(&sources, options, cancel)?;
    let blocks = keys::blocks(&ids_left, &ids_right, deadline);
    let approximate = Instant::now() > deadline;
    check(cancel)?;
    Ok(Comparison {
        sources,
        blocks,
        options,
        identical,
        approximate,
        duplicate_keys,
    })
}

fn source(text: Arc<String>) -> Result<Source, DiffError> {
    let lines = LineIndex::new(&text);
    if lines.len() > MAX_LINES {
        return Err(DiffError::TooManyLines);
    }
    Ok(Source { text, lines })
}

fn check(cancel: &AtomicBool) -> Result<(), DiffError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DiffError::Cancelled);
    }
    Ok(())
}

impl Comparison {
    /// The text that [`Comparison::line_range`] points into.
    pub fn source(&self, side: Side) -> &str {
        &self.side(side).text
    }

    pub fn line_count(&self, side: Side) -> usize {
        self.side(side).lines.len()
    }

    /// The bytes of a line (0-based) without its line break; empty for an unknown line.
    pub fn line_range(&self, side: Side, line: usize) -> Range<usize> {
        self.line(side, line).0
    }

    /// Byte ranges of the words that differ between two paired lines; `None` where the spec
    /// shows no word highlight.
    pub fn words(&self, left: usize, right: usize) -> Option<WordDiff> {
        let (left, right) = (
            self.line_range(Side::Left, left),
            self.line_range(Side::Right, right),
        );
        let mut diff = words::diff(
            &self.source(Side::Left)[left.clone()],
            &self.source(Side::Right)[right.clone()],
            self.options,
        )?;
        for (ranges, offset) in [(&mut diff.left, left.start), (&mut diff.right, right.start)] {
            for range in ranges {
                *range = range.start + offset..range.end + offset;
            }
        }
        Some(diff)
    }

    /// Runs of adjacent non-equal lines.
    pub fn change_count(&self) -> usize {
        self.changed().count()
    }

    pub fn added(&self) -> usize {
        self.changed().map(|block| block.right.len()).sum()
    }

    pub fn removed(&self) -> usize {
        self.changed().map(|block| block.left.len()).sum()
    }

    pub fn is_approximate(&self) -> bool {
        self.approximate
    }

    /// Whether the sources are the canonical text, labelled `Compared as JSON`.
    pub fn is_json(&self) -> bool {
        self.duplicate_keys.is_some()
    }

    /// Says how many duplicate keys each side has, if either has one.
    pub fn duplicate_note(&self) -> Option<String> {
        self.duplicate_keys
            .filter(|keys| *keys != (0, 0))
            .map(|(left, right)| {
                format!("Duplicate keys: {left} on the left, {right} on the right.")
            })
    }

    /// `3 changes · +5 −2`.
    pub fn status(&self) -> String {
        let changes = self.change_count();
        let plural = if changes == 1 { "" } else { "s" };
        format!(
            "{changes} change{plural} · +{} −{}",
            self.added(),
            self.removed()
        )
    }

    /// What to say when there is no change.
    pub fn equality_message(&self) -> Option<&'static str> {
        if self.identical {
            Some("The two sides are identical.")
        } else if self.change_count() == 0 {
            Some("No differences with the current options.")
        } else {
            None
        }
    }

    fn changed(&self) -> impl Iterator<Item = &Block> {
        self.blocks.iter().filter(|block| block.changed)
    }

    fn side(&self, side: Side) -> &Source {
        match side {
            Side::Left => &self.sources[0],
            Side::Right => &self.sources[1],
        }
    }

    fn line(&self, side: Side, line: usize) -> (Range<usize>, Option<LineEnding>) {
        let source = self.side(side);
        source
            .lines
            .line(&source.text, line)
            .unwrap_or((0..0, None))
    }

    /// Whether the left and the right line of a pair show `␍`: only a differing CR does, and
    /// only while line endings are compared.
    fn carriage_returns(&self, left: usize, right: usize) -> (bool, bool) {
        if self.options.ignore_line_endings {
            return (false, false);
        }
        let crlf = |side, line| self.line(side, line).1 == Some(LineEnding::CrLf);
        let (left, right) = (crlf(Side::Left, left), crlf(Side::Right, right));
        (left && !right, right && !left)
    }
}

#[cfg(test)]
mod tests;
