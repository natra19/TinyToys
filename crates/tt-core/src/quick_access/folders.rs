//! Known-folder `%VAR%` prefixes of stored paths. The values come from an injected lookup.

use super::model::comparable_path;

#[cfg(test)]
mod tests;

/// The variables a new path may be shortened to.
pub const KNOWN_FOLDERS: [&str; 8] = [
    "LOCALAPPDATA",
    "APPDATA",
    "USERPROFILE",
    "PUBLIC",
    "ProgramData",
    "ProgramFiles(x86)",
    "ProgramFiles",
    "SystemRoot",
];

/// Replaces the longest known-folder prefix of an absolute path by its `%VAR%`.
pub fn shorten_path(path: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut best: Option<(usize, &str)> = None;
    for name in KNOWN_FOLDERS {
        let Some(folder) = lookup(name) else {
            continue;
        };
        let folder = folder.trim_end_matches(['\\', '/']);
        let length = folder.len();
        let Some(head) = path.get(..length) else {
            continue;
        };
        let at_boundary = matches!(path.as_bytes().get(length), None | Some(b'\\' | b'/'));
        let longer = best.is_none_or(|(found, _)| length > found);
        if length > 0 && longer && at_boundary && comparable_path(head) == comparable_path(folder) {
            best = Some((length, name));
        }
    }
    match best {
        Some((length, name)) => format!("%{name}%{}", &path[length..]),
        None => path.to_owned(),
    }
}

/// Expands a leading `%VAR%`. `None` when the lookup does not know the variable.
pub fn expand_path(stored: &str, lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    let Some((name, rest)) = split_variable(stored) else {
        return Some(stored.to_owned());
    };
    let folder = lookup(name)?;
    Some(format!("{}{rest}", folder.trim_end_matches(['\\', '/'])))
}

/// `%NAME%rest`, with nothing or a separator after the variable.
fn split_variable(path: &str) -> Option<(&str, &str)> {
    let (name, rest) = path.strip_prefix('%')?.split_once('%')?;
    let ends_well = rest.is_empty() || rest.starts_with(['\\', '/']);
    (!name.is_empty() && ends_well).then_some((name, rest))
}

/// A drive path, a UNC path or a `%VAR%` path.
pub(super) fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    drive || path.starts_with(r"\\") || split_variable(path).is_some()
}
