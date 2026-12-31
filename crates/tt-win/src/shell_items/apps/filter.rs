//! Which entries of the app list are apps. Facts about the target decide, because names are
//! translated.

#[cfg(test)]
mod tests;

pub(super) struct Entry<'a> {
    pub(super) name: &'a str,
    pub(super) app_id: &'a str,
    pub(super) target: Option<&'a str>,
    pub(super) arguments: Option<&'a str>,
}

/// Targets that are something to read, not something to run.
const DOCUMENTS: [&str; 11] = [
    "chm", "hlp", "htm", "html", "mht", "txt", "rtf", "pdf", "md", "url", "xml",
];

/// Whether the entry is not a web link, an uninstaller or a help entry.
pub(super) fn is_app(entry: &Entry) -> bool {
    let target = entry.target.unwrap_or(entry.app_id);
    !(is_web_link(entry.app_id) || is_web_link(target))
        && !is_document(target)
        && !is_uninstaller(entry, target)
}

fn is_web_link(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

fn file_name(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.to_lowercase()
}

fn is_document(target: &str) -> bool {
    file_name(target)
        .rsplit_once('.')
        .is_some_and(|(_, extension)| DOCUMENTS.contains(&extension))
}

fn is_uninstaller(entry: &Entry, target: &str) -> bool {
    let file = file_name(target);
    let Some(stem) = file.strip_suffix(".exe") else {
        // with nothing else to go by, the English word
        return entry.target.is_none() && entry.name.to_lowercase().starts_with("uninstall ");
    };
    if stem == "msiexec" {
        return entry.arguments.is_some_and(removes_a_product);
    }
    stem.starts_with("unins") || stem.ends_with("uninstall") || stem.ends_with("uninstaller")
}

/// `msiexec /x{...}` or `/uninstall`.
fn removes_a_product(arguments: &str) -> bool {
    arguments.split_whitespace().any(|argument| {
        let argument = argument.to_ascii_lowercase();
        let Some(switch) = argument.strip_prefix(['/', '-']) else {
            return false;
        };
        switch == "x" || switch.starts_with("x{") || switch == "uninstall"
    })
}
