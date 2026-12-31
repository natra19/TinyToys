//! What can go wrong, with the messages of the spec.

use super::position::Position;

/// Invalid input at a place in the source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Line {}, column {}: {reason}", at.line, at.column)]
pub struct SyntaxError {
    pub at: Position,
    /// May quote the input: show it, never log it.
    pub reason: String,
}

/// Why there is no result. `Display` is the text shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Syntax(#[from] SyntaxError),
    #[error("That's too large. The limit is 16 MB.")]
    InputTooLarge,
    #[error("Nested too deeply (limit {0}).")]
    TooDeep(usize),
    #[error("This XML is too complex to read.")]
    TooComplexXml,
    #[error("The result is too large.")]
    OutputTooLarge,
    #[error("This SQL is too large to format.")]
    SqlTooLarge,
    #[error("That's too large for TOML. The limit is 2 MB.")]
    TomlTooLarge,
    #[error("That's too large for YAML. The limit is 4 MB.")]
    YamlTooLarge,
    #[error("Too many items for the tree.")]
    TooManyItems,
    /// A warning, not invalid input.
    #[error("DOCTYPE isn't supported for validation or tree. Beautify still works.")]
    Doctype,
    #[error("Formatting would change the content.")]
    WouldChange,
    #[error("This format can't be minified.")]
    NoMinify,
    #[error("Too many rows to expand all.")]
    TooManyRows,
    #[error("This format has no tree.")]
    NoTree,
    #[error("Couldn't process this text.")]
    Crashed,
    #[error("Cancelled.")]
    Cancelled,
}

impl Error {
    /// The kind, safe to log: it never carries content.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Syntax(_) => "syntax",
            Error::InputTooLarge => "input-too-large",
            Error::TooDeep(_) => "too-deep",
            Error::TooComplexXml => "xml-too-complex",
            Error::OutputTooLarge => "output-too-large",
            Error::SqlTooLarge => "sql-too-large",
            Error::TomlTooLarge => "toml-too-large",
            Error::YamlTooLarge => "yaml-too-large",
            Error::TooManyItems => "too-many-items",
            Error::Doctype => "doctype",
            Error::WouldChange => "would-change",
            Error::NoMinify => "no-minify",
            Error::TooManyRows => "too-many-rows",
            Error::NoTree => "no-tree",
            Error::Crashed => "crashed",
            Error::Cancelled => "cancelled",
        }
    }
}
