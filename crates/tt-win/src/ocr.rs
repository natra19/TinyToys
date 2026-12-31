//! Text recognition: the Windows engine (`Windows.Media.Ocr`) here, the downloaded one in
//! [`tesseract`]. Both calls block for seconds and belong on a worker thread. Nothing here
//! logs: what was read is content.

pub mod catalog;
pub mod fod;
mod layout;
mod picture;
pub mod tesseract;
mod windows_engine;

pub use windows_engine::{languages, read, user_languages};

/// Stops a reading or a download from another thread. It stays cancelled: one per action.
pub use crate::http::Cancel;

/// The most text returned from one picture: 1 MiB.
pub const MAX_TEXT: usize = 1 << 20;

/// A language Windows can read on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// BCP-47, such as `en-US` or `zh-Hans-CN`.
    pub tag: String,
    /// The language's own name in its own script (e.g. `Deutsch`, `日本語`).
    pub name: String,
    /// Display name in the user's UI language (for search).
    pub display_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OcrError {
    #[error("Windows has no reader for this language")]
    NoReader,
    #[error("cancelled")]
    Cancelled,
    #[error("reading took too long")]
    TimedOut,
    #[error("the picture holds more text than can be returned")]
    TooMuchText,
    #[error("Windows error {0:#010x}")]
    Windows(i32),
}

/// The language to read in: the `ocr_language` setting, else the first of the user's Windows
/// languages. `None` only when both are empty.
pub fn wanted_language<'a>(setting: &'a str, user: &'a [String]) -> Option<&'a str> {
    Some(setting.trim())
        .filter(|tag| !tag.is_empty())
        .or_else(|| user.first().map(String::as_str))
}

/// The reader for `tag`: the same tag (including Windows aliases such as `zh-CN` /
/// `zh-Hans-CN`), else one of the same primary language (`vi` for `vi-VN`).
pub fn matching<'a>(available: &'a [Language], tag: &str) -> Option<&'a Language> {
    let primary = |tag: &str| {
        tag.split('-')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    available
        .iter()
        .find(|language| catalog::same_tag(&language.tag, tag))
        .or_else(|| {
            available
                .iter()
                .find(|language| primary(&language.tag) == primary(tag))
        })
}

#[cfg(test)]
mod tests;
