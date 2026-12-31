//! Markdown escaping, only where a character would otherwise mean something, and URL checks.

/// Longer URLs are not kept: a link split over many lines repeats its URL on each one.
const MAX_URL_BYTES: usize = 4096;
const SCHEMES: [&str; 3] = ["http:", "https:", "mailto:"];

/// The URL if it may stay a link.
pub(super) fn safe_url(url: &str) -> Option<String> {
    if url.len() > MAX_URL_BYTES {
        return None;
    }
    let url: String = url.trim().chars().filter(|c| !c.is_control()).collect();
    let allowed = SCHEMES.iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    allowed.then_some(url)
}

/// Percent-encodes what would end a Markdown link destination early.
pub(super) fn link_destination(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes inline syntax. `in_link` also escapes brackets.
pub(super) fn escape(text: &str, in_link: bool) -> String {
    let brackets = in_link || text.contains("](") || text.contains("][") || text.contains("]:");
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        let spaced = |side: Option<char>| side.is_none_or(char::is_whitespace);
        let needed = match c {
            '\\' => next.is_none_or(|n| n.is_ascii_punctuation()),
            '`' => true,
            '*' => !(spaced(previous) && spaced(next)),
            '_' => {
                let in_word = previous.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric);
                !in_word && !(spaced(previous) && spaced(next))
            }
            '~' => previous == Some('~') || next == Some('~'),
            '[' | ']' => brackets,
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || "/!?".contains(n)),
            '&' => is_entity(&text[index + 1..]),
            _ => false,
        };
        if needed {
            out.push('\\');
        }
        out.push(c);
        previous = Some(c);
    }
    out
}

/// Whether the text after `&` completes a character reference.
fn is_entity(rest: &str) -> bool {
    let name = rest.strip_prefix('#').unwrap_or(rest);
    let length = name
        .bytes()
        .take(32)
        .take_while(u8::is_ascii_alphanumeric)
        .count();
    length > 0 && name[length..].starts_with(';')
}

/// Escapes block syntax at the start of a line. `text` is the unescaped line, `escaped` the
/// result of [`escape`] on it.
pub(super) fn escape_line_start(text: &str, escaped: String) -> String {
    let followed_by_space = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
    let only = |c: char| text.chars().all(|x| x == c || x == ' ');
    let block = match text.chars().next() {
        Some('#') => followed_by_space(text.trim_start_matches('#')),
        Some('>') => true,
        Some('-') => followed_by_space(&text[1..]) || only('-'),
        Some('+') => followed_by_space(&text[1..]),
        Some('=') => only('='),
        // A lone `*` or `_` between spaces is not escaped inline but starts a list or rule.
        Some('*') => !escaped.starts_with('\\') && (followed_by_space(&text[1..]) || only('*')),
        _ => false,
    };
    if block {
        return format!("\\{escaped}");
    }
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &text[digits..];
    if (1..=9).contains(&digits) && rest.starts_with(['.', ')']) && followed_by_space(&rest[1..]) {
        return format!("{}\\{}", &escaped[..digits], &escaped[digits..]);
    }
    escaped
}
