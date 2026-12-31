//! Importing other tools' files. cURL is in [`crate::curl`].
//!
//! Every importer is a pure function from bytes to a [`Bundle`]: a collection model, the secret
//! values that must go to the local store, and a [`Report`] of what was not brought over. The
//! files are hostile input: sizes, depth and counts are limited, nothing they point to is read
//! and no script is run.

mod bundle;
pub(crate) mod finish;
pub(crate) mod limits;
mod read;
pub(crate) mod report;

pub mod bruno;
pub mod har;
pub mod http_file;
pub mod openapi;
pub mod postman;

use thiserror::Error;

pub use bundle::{Bundle, EnvironmentItem, FolderItem, Item, Secret, empty_request};
pub use report::{LeftOut, Report};

pub(crate) use bundle::folder;

/// Bytes of one imported file.
pub const MAX_INPUT: usize = 16 * 1024 * 1024;

/// Random bytes from the caller; the keys of the imported Auth secrets come from them.
pub type Seed = [u8; 16];

/// Why nothing was imported. No variant holds anything of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ImportError {
    #[error("Couldn't import: the file is larger than 16 MB. Nothing was created.")]
    TooLarge,
    #[error("Couldn't import: the files are too many or too large. Nothing was created.")]
    TooMany,
    #[error("Couldn't import: the file is not UTF-8 or UTF-16 text. Nothing was created.")]
    NotText,
    #[error(
        "Couldn't import: the file is not valid {0}, or is nested too deeply. Nothing was created."
    )]
    Invalid(&'static str),
    #[error("Couldn't import: this is not {0}. Nothing was created.")]
    NotThisFormat(&'static str),
    #[error(
        "Couldn't import: this is Swagger 2.0. Only OpenAPI 3 can be imported. Nothing was created."
    )]
    Swagger2,
    #[error("Couldn't import: there is no request in it. Nothing was created.")]
    Empty,
}

#[cfg(test)]
mod tests;
