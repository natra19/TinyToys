//! Desk Notes: quick notes kept as one Markdown file each.
//!
//! `store` holds the files, `engine` the behaviour, `worker` does the file work away from the
//! UI thread and `module` connects it all to the app.

mod clipboard;
mod engine;
mod links;
mod module;
pub mod store;
pub mod windows;
mod worker;

pub use module::DeskNotes;
