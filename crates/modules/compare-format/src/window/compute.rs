//! The work of one Format job, on the worker: detect, format, index and build the tree.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::viewer::{Content, Document, Language};
use tt_format::tree::Tree;
use tt_format::{self as format, Error, Format, Indent, Note, Request, Style};

pub(super) struct Input {
    pub(super) text: Arc<str>,
    pub(super) extension: Option<String>,
    /// The user's choice; `None` detects.
    pub(super) chosen: Option<Format>,
    pub(super) style: Style,
    pub(super) indent: Indent,
    pub(super) tree: bool,
}

pub(super) struct Output {
    pub(super) text: Arc<str>,
    pub(super) content: Content,
    pub(super) lines: usize,
    pub(super) note: Option<Note>,
}

pub(super) struct Computed {
    /// `None`: the format is unknown.
    pub(super) format: Option<Format>,
    pub(super) result: Option<Result<Output, Error>>,
    /// Built when asked for and the input is valid.
    pub(super) tree: Option<Result<Tree, Error>>,
}

pub(super) fn can_minify(format: Format) -> bool {
    !matches!(format, Format::Yaml | Format::Toml | Format::Sql)
}

pub(super) fn has_tree(format: Format) -> bool {
    matches!(format, Format::Json | Format::Jsonc | Format::Xml)
}

fn language(format: Format) -> Language {
    match format {
        Format::Json | Format::Jsonc => Language::Json,
        Format::Xml => Language::Xml,
        Format::Yaml | Format::Toml | Format::Sql => Language::Plain,
    }
}

pub(super) fn compute(input: &Input, cancel: &AtomicBool) -> Computed {
    let started = Instant::now();
    let format = input
        .chosen
        .or_else(|| format::detect_cancellable(input.extension.as_deref(), &input.text, cancel));
    let result = format.map(|format| run(input, format, cancel));
    let tree = match (&result, format) {
        (Some(Ok(_)), Some(format)) if input.tree && has_tree(format) => {
            Some(Tree::build(format, &input.text, cancel))
        }
        _ => None,
    };
    // sizes, format, duration and error kind only
    tracing::debug!(
        bytes = input.text.len(),
        format = format.map(Format::name),
        ms = started.elapsed().as_millis() as u64,
        error = result
            .as_ref()
            .and_then(|r| r.as_ref().err())
            .map(Error::kind),
        "formatted"
    );
    Computed {
        format,
        result,
        tree,
    }
}

fn run(input: &Input, format: Format, cancel: &AtomicBool) -> Result<Output, Error> {
    let style = if can_minify(format) {
        input.style
    } else {
        Style::Beautify
    };
    let request = Request {
        format,
        text: &input.text,
        style,
        indent: input.indent,
    };
    let formatted = format::run(&request, cancel)?;
    let text: Arc<str> = formatted.text.into();
    let document = Document::new(text.clone(), language(format), cancel).ok_or(Error::Cancelled)?;
    let lines = document.line_count();
    Ok(Output {
        text,
        content: Content::plain(document),
        lines,
        note: formatted.note,
    })
}
