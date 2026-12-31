//! The work of one comparison, on the worker: diff the two texts and make their documents.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::diff::{self, Comparison, DiffError, Options, Side};
use crate::viewer::{Document, Language};
use tt_format::{self as format, Format, json};

pub(super) struct Input {
    pub(super) texts: [Arc<str>; 2],
    pub(super) extensions: [Option<String>; 2],
    pub(super) options: Options,
}

pub(super) struct Done {
    pub(super) comparison: Arc<Comparison>,
    pub(super) documents: [Document; 2],
}

/// The colouring a side is detected as. Without an extension to say so, JSON has to parse:
/// detection also calls a broken `[section]` file JSON, to show its error.
fn detected(extension: Option<&str>, text: &str, cancel: &AtomicBool) -> Language {
    let named = extension.and_then(format::format_of_extension).is_some();
    match format::detect_cancellable(extension, text, cancel) {
        Some(Format::Json | Format::Jsonc) if named || json::parse(text, cancel).is_ok() => {
            Language::Json
        }
        Some(Format::Xml) => Language::Xml,
        _ => Language::Plain,
    }
}

/// Colour only when both sides are of the same coloured format.
fn language(input: &Input, cancel: &AtomicBool) -> Language {
    if input.options.as_json {
        return Language::Json;
    }
    let of = |side: usize| {
        detected(
            input.extensions[side].as_deref(),
            &input.texts[side],
            cancel,
        )
    };
    let left = of(0);
    if left != Language::Plain && of(1) == left {
        left
    } else {
        Language::Plain
    }
}

pub(super) fn compute(input: &Input, cancel: &AtomicBool) -> Result<Done, DiffError> {
    let started = Instant::now();
    let language = language(input, cancel);
    let owned = |side: usize| Arc::new(String::from(&*input.texts[side]));
    let compared = diff::compare(
        owned(0),
        owned(1),
        input.options,
        cancel,
        started + diff::DEADLINE,
    );
    // sizes, duration and whether it worked only
    tracing::debug!(
        left = input.texts[0].len(),
        right = input.texts[1].len(),
        ms = started.elapsed().as_millis() as u64,
        ok = compared.is_ok(),
        "compared"
    );
    let comparison = Arc::new(compared?);
    let document = |side| {
        Document::new(comparison.source(side).into(), language, cancel).ok_or(DiffError::Cancelled)
    };
    let documents = [document(Side::Left)?, document(Side::Right)?];
    Ok(Done {
        comparison,
        documents,
    })
}
