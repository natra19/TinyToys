//! Detection, formatting, validation and trees. Pure logic.
//!
//! - [`run`]: validate and beautify or minify one input.
//! - [`detect`]: the format of a text.
//! - [`json::parse`]: the parsed structure of a JSON or JSONC text ("Compare as JSON").
//! - [`tree::Tree`]: the tree view of JSON and XML.
//!
//! Every formatter changes layout only. Errors carry 1-based line and character column.

mod detect;
mod error;
mod guard;
pub mod json;
mod output;
mod position;
mod run;
mod sql;
mod toml;
pub mod tree;
mod xml;
mod yaml;

pub use detect::{Format, detect, detect_cancellable, format_of_extension};
pub use error::{Error, SyntaxError};
pub use position::{Position, position};
pub use run::{Formatted, Indent, Note, Request, Style, run};

/// Largest input, in UTF-8 bytes.
pub const MAX_INPUT: usize = 16 * 1024 * 1024;
/// Largest formatted output, in bytes.
pub const MAX_OUTPUT: usize = 64 * 1024 * 1024;
/// Largest TOML input, in bytes: its parsers need hundreds of bytes per byte.
pub const MAX_TOML: usize = 2 * 1024 * 1024;
/// Largest YAML input, in bytes.
pub const MAX_YAML: usize = 4 * 1024 * 1024;
/// Deepest nesting of JSON.
pub const MAX_JSON_DEPTH: usize = 500;
/// Deepest nesting of TOML arrays and inline tables: its parser stops there.
pub const MAX_TOML_DEPTH: usize = 80;
/// Deepest nesting of XML, YAML, TOML keys, and SQL parentheses and `CASE`.
pub const MAX_DEPTH: usize = tt_core::xml_guard::MAX_DEPTH;

#[cfg(test)]
mod tests;
