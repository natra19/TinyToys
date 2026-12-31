//! The few inline CSS properties that change the result. Office and Google Docs express
//! formatting with them.

/// `None` means "inherit".
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Style {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub strike: bool,
    pub monospace: bool,
    /// Whether whitespace is preserved.
    pub preformatted: Option<bool>,
    pub hidden: bool,
    /// The bullet or number Word puts in front of a list paragraph.
    pub word_list_marker: bool,
    /// Nesting level (from 1) of a Word list paragraph.
    pub word_list_level: Option<u8>,
}

pub(super) fn parse(css: &str) -> Style {
    let mut style = Style::default();
    for declaration in css.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value.trim().to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "font-weight" => {
                let heavy = value.parse::<u16>().is_ok_and(|w| w >= 600);
                style.bold = Some(heavy || value.starts_with("bold"));
            }
            "font-style" => style.italic = Some(value == "italic" || value == "oblique"),
            "text-decoration" | "text-decoration-line" => {
                style.strike = value.contains("line-through");
            }
            "font-family" => style.monospace = is_monospace(&value),
            "white-space" => style.preformatted = Some(value.starts_with("pre")),
            "display" => style.hidden = value == "none",
            "mso-list" if value == "ignore" => style.word_list_marker = true,
            "mso-list" => {
                style.word_list_level = value
                    .split_whitespace()
                    .find_map(|word| word.strip_prefix("level")?.parse().ok());
            }
            _ => {}
        }
    }
    style
}

fn is_monospace(families: &str) -> bool {
    [
        "monospace",
        "consolas",
        "courier",
        "menlo",
        "cascadia",
        "source code",
        "roboto mono",
    ]
    .iter()
    .any(|name| families.contains(name))
}
