//! Keys that appear twice in one object. They are kept, and reported.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use super::lexer::{identity, unescape};
use super::parser::{Dialect, Event, walk};
use crate::Error;
use crate::position::{Cursor, Position};

/// Most duplicates listed with their positions.
pub const MAX_LISTED_DUPLICATES: usize = 50;

/// One repeated key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    /// Unescaped. Content: show it, never log it.
    pub key: String,
    pub at: Position,
    pub first: Position,
}

/// Every repeat counts; only the first [`MAX_LISTED_DUPLICATES`] are listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Duplicates {
    pub count: usize,
    pub listed: Vec<Duplicate>,
}

/// Validates `source` in `dialect` and collects its duplicate keys.
pub(crate) fn find_duplicates(
    source: &str,
    dialect: Dialect,
    cancel: &AtomicBool,
) -> Result<Duplicates, Error> {
    let mut objects: Vec<HashMap<String, usize>> = Vec::new();
    let mut count = 0;
    let mut listed: Vec<(String, usize, usize)> = Vec::new();
    walk(source, dialect, cancel, &mut |event| {
        match event {
            // Arrays get a map too, which stays empty, so that closing needs no kind.
            Event::Open(_) => objects.push(HashMap::new()),
            Event::Close(_) => {
                objects.pop();
            }
            Event::Key(token) => {
                let key = identity(token.text(source));
                let Some(keys) = objects.last_mut() else {
                    return Ok(());
                };
                if let Some(&first) = keys.get(&key) {
                    count += 1;
                    if listed.len() < MAX_LISTED_DUPLICATES {
                        listed.push((unescape(token.text(source)), token.start, first));
                    }
                } else {
                    keys.insert(key, token.start);
                }
            }
            Event::Scalar(_) => {}
        }
        Ok(())
    })?;
    // Repeats arrive in source order; first occurrences need their own pass order.
    let (mut at, mut first) = (Cursor::new(source), Cursor::new(source));
    let listed = listed
        .into_iter()
        .map(|(key, offset, first_offset)| Duplicate {
            key,
            at: at.at(offset),
            first: first.at(first_offset),
        })
        .collect();
    Ok(Duplicates { count, listed })
}
