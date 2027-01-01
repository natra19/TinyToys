//! New file names: a rename, and the name of an edited copy. Pure.

/// Why a typed name cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameError {
    Empty,
    Characters,
    Ending,
    Reserved,
    TooLong,
}

impl NameError {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Empty => "Type a name.",
            Self::Characters => "A name can\u{2019}t contain \\ / : * ? \" < > |",
            Self::Ending => "A name can\u{2019}t end with a dot.",
            Self::Reserved => "Windows keeps this name for itself.",
            Self::TooLong => "The name is too long.",
        }
    }
}

pub(crate) const TAKEN: &str = "A file with this name is already there.";
/// Longest file name of NTFS, in UTF-16 units.
const LONGEST: usize = 255;
const EDITED: &str = " (edited)";

/// The name before its extension, and the extension with its dot.
pub(crate) fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// `typed` as the new name of `current`, whose extension stays. `None` when nothing changes.
pub(crate) fn new_name(typed: &str, current: &str) -> Result<Option<String>, NameError> {
    let (_, extension) = split(current);
    let mut stem = typed.trim();
    // the extension typed as well is not doubled
    if let Some(cut) = stem.len().checked_sub(extension.len())
        && !extension.is_empty()
        && stem.is_char_boundary(cut)
        && stem[cut..].eq_ignore_ascii_case(extension)
    {
        stem = stem[..cut].trim_end();
    }
    if stem.is_empty() {
        return Err(NameError::Empty);
    }
    if stem
        .chars()
        .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
    {
        return Err(NameError::Characters);
    }
    if stem.ends_with('.') {
        return Err(NameError::Ending);
    }
    if reserved(stem) {
        return Err(NameError::Reserved);
    }
    let name = format!("{stem}{extension}");
    if name.encode_utf16().count() > LONGEST {
        return Err(NameError::TooLong);
    }
    Ok((name != current).then_some(name))
}

/// A device name, with or without something after a dot.
fn reserved(stem: &str) -> bool {
    let first = stem.split('.').next().unwrap_or(stem).trim_end();
    let upper = first.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            upper.strip_prefix(port).is_some_and(|rest| {
                rest.len() == 1 && rest.starts_with(|c: char| c.is_ascii_digit())
            })
        })
}

/// `<name> (edited).png`, the name an edited picture is first saved under.
pub(crate) fn edited_name(original: &str) -> String {
    let (stem, _) = split(original);
    let stem = stem.strip_suffix(EDITED).unwrap_or(stem);
    // room for ` (edited)`, ` (999)` and `.png`
    let room = LONGEST - 20;
    let mut used = 0;
    let stem: String = stem
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= room
        })
        .collect();
    format!("{stem}{EDITED}.png")
}
