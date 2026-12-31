//! File and folder names made from titles, and the only kind of path the store accepts.

use std::fmt;
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use unicode_segmentation::UnicodeSegmentation;

/// Characters of a name made from a title.
const MAX_NAME: usize = 60;
/// Numbers tried before giving up on a free name.
const MAX_CLASHES: u32 = 10_000;

const RESERVED: [&str; 7] = [
    "con",
    "prn",
    "aux",
    "nul",
    "collection",
    "folder",
    "environments",
];

/// A name made from `title`: lower case letters and digits of any language, everything else
/// becomes `-`; `fallback` if nothing is left.
pub fn slug(title: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut length = 0;
    let mut gap = false;
    let normalised: String = title
        .nfc()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect();
    for grapheme in normalised.graphemes(true) {
        let mut chars = grapheme.chars();
        if !chars.next().is_some_and(char::is_alphanumeric) {
            gap = true;
            continue;
        }
        let kept: String = grapheme
            .chars()
            .filter(|&c| c.is_alphanumeric() || is_combining_mark(c))
            .collect();
        let dash = usize::from(gap && !out.is_empty());
        let added = kept.chars().count() + dash;
        if length + added > MAX_NAME {
            break;
        }
        if dash == 1 {
            out.push('-');
        }
        out.push_str(&kept);
        length += added;
        gap = false;
    }
    if out.is_empty() {
        out = fallback.to_owned();
    }
    if is_reserved(&out) {
        out.push_str("-1");
    }
    out
}

fn is_reserved(name: &str) -> bool {
    let device = |prefix: &str| {
        name.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(chars.next(), Some('0'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
        })
    };
    RESERVED.contains(&name) || device("com") || device("lpt")
}

/// How names are compared: Windows ignores case.
pub(crate) fn fold(name: &str) -> String {
    name.to_lowercase()
}

/// `<stem><extension>`, or with `-2`, `-3`… if `taken` says the name is in use.
pub fn free_name(stem: &str, extension: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    std::iter::once(format!("{stem}{extension}"))
        .chain((2..MAX_CLASHES).map(|n| format!("{stem}-{n}{extension}")))
        .find(|name| !taken(name))
}

/// Whether `name` is one plain component: nothing that Windows reads as another place.
pub(crate) fn is_plain_component(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

/// A path below the collection folder, made of plain names only; `""` is the folder itself.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(Vec<String>);

impl RelPath {
    pub fn root() -> Self {
        Self::default()
    }

    /// Parts separated by `/`. `None` for `..`, absolute paths and other hostile names.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self::root());
        }
        text.split('/')
            .map(|part| is_plain_component(part).then(|| part.to_owned()))
            .collect::<Option<Vec<_>>>()
            .map(Self)
    }

    pub fn join(&self, name: &str) -> Option<Self> {
        is_plain_component(name).then(|| {
            let mut parts = self.0.clone();
            parts.push(name.to_owned());
            Self(parts)
        })
    }

    pub fn parts(&self) -> &[String] {
        &self.0
    }

    pub fn depth(&self) -> usize {
        self.0.len()
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn name(&self) -> &str {
        self.0.last().map_or("", String::as_str)
    }

    pub fn parent(&self) -> Self {
        Self(self.0[..self.0.len().saturating_sub(1)].to_vec())
    }

    /// Whether this is `other` or lies below it.
    pub fn starts_with(&self, other: &RelPath) -> bool {
        self.0.len() >= other.0.len() && self.0[..other.0.len()] == other.0[..]
    }

    /// This path with the leading `from` replaced by `to`, if it lies below `from`.
    pub fn moved(&self, from: &RelPath, to: &RelPath) -> Option<Self> {
        self.starts_with(from).then(|| {
            let mut parts = to.0.clone();
            parts.extend_from_slice(&self.0[from.0.len()..]);
            Self(parts)
        })
    }

    /// One component at a time: a `\\?\` path does not accept `/`.
    pub(crate) fn under(&self, root: &Path) -> PathBuf {
        let mut path = root.to_path_buf();
        path.extend(&self.0);
        path
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("/"))
    }
}

/// Names of a collection stay out of logs.
impl fmt::Debug for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RelPath(depth {})", self.depth())
    }
}
