//! The files a question is about: every one on its own row with its whole path, so that what a
//! button grants can be read. Those outside the collection and dot files come first.

use std::path::{Path, PathBuf};

use crate::trust::text;

/// Above this a question is a list nobody reads to the end: the request is refused instead.
pub(super) const MAX_ASKED: usize = 50;

pub(super) fn too_many_files(count: usize) -> String {
    format!(
        "This request would send {count} files that need your permission, more than the \
         {MAX_ASKED} one question can show. Nothing was sent."
    )
}

fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

/// Outside the collection first, then what has a name starting with a dot.
fn rank(path: &Path, root: Option<&Path>) -> (bool, bool) {
    let below = root.and_then(|root| path.strip_prefix(root).ok());
    let dotted = below
        .unwrap_or(path)
        .components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with('.'));
    (below.is_some(), !dotted)
}

pub(super) fn file_rows(paths: &[PathBuf], root: Option<&Path>) -> Vec<(&'static str, String)> {
    let root = root.map(plain);
    let mut files: Vec<PathBuf> = Vec::new();
    for path in paths.iter().map(|path| plain(path)) {
        if !files.contains(&path) {
            files.push(path);
        }
    }
    // stable: within a group the order of the request stays
    files.sort_by_key(|path| rank(path, root.as_deref()));
    files
        .iter()
        .map(|path| ("File", text::full(&path.to_string_lossy())))
        .collect()
}

#[cfg(test)]
mod tests;
