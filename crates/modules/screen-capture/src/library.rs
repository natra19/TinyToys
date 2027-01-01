//! The `Captures` window: the saved pictures and recordings, and what can be done with them.
//!
//! [`window::Library`] owns the window. Reading folders, thumbnails, the clipboard, deleting and
//! renaming run on one worker thread that lives as long as the window. No name or path is logged.

mod cache;
pub(crate) mod disk;
pub(crate) mod items;
mod layout;
mod names;
mod selection;
pub(crate) mod window;
pub(crate) mod worker;

pub(crate) use names::edited_name;

#[cfg(test)]
pub(crate) mod tests;
