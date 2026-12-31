//! Which links a note may open.

const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];
/// The longest address Windows handles.
const MAX_LENGTH: usize = 2083;

/// Only web and mail addresses, without spaces or control characters.
pub(crate) fn allowed(url: &str) -> bool {
    let known = SCHEMES.iter().any(|scheme| {
        url.len() > scheme.len()
            && url.as_bytes()[..scheme.len()].eq_ignore_ascii_case(scheme.as_bytes())
    });
    known && url.len() <= MAX_LENGTH && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_and_mail_addresses_open() {
        for url in ["http://a.b", "HTTPS://a.b/c?d=1&e=2", "mailto:a@b.c"] {
            assert!(allowed(url), "{url}");
        }
        let refused = [
            "file:///C:/Windows/win.ini",
            "ms-settings:",
            "javascript:alert(1)",
            "C:\\Windows\\System32\\calc.exe",
            "\\\\server\\share",
            "http://",
            " https://a.b",
            "https://a.b\" --flag",
            "https://a.b\r\ncalc",
        ];
        for url in refused {
            assert!(!allowed(url), "{url}");
        }
    }
}
