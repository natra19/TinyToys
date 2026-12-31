//! Downloading, checking, running and removing Tesseract. Nothing is fetched unless
//! [`Tesseract::install`] is called.

mod child;
mod download;
mod plan;
mod store;

pub use child::RunError;
pub use download::InstallError;
pub use store::{Status, Tesseract};

#[cfg(test)]
mod tests;
