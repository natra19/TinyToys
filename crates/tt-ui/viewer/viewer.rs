//! The read-only text viewer the window is built from (`ui/viewer.slint`).
//!
//! The owner makes [`Document`]s and a [`RowSource`] (usually on a worker), wraps them in a
//! [`Content`] and gives it to a [`Viewer`]. The viewer wraps lines to its width, builds only
//! the rows the list asks for, and handles selection, keys, copy, gaps and go to line.

mod controller;
mod document;
mod label;
mod map;
mod runs;
mod source;
mod syntax;
mod view;
mod wrap;

#[cfg(test)]
mod render_tests;

pub use controller::{IndexJob, Indexed, Viewer};
pub use document::{Document, LineIndex, Side};
pub use source::{
    Cell, Content, Entry, Found, Layout, ListSource, Mark, Node, PlainSource, Row, RowSource,
};
pub(crate) use syntax::Class;
pub use syntax::Language;
pub use wrap::ROW_CAP;
