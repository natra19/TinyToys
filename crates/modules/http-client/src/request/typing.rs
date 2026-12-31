//! The typing help of the body editor, as a pure function: what a key does to the text and
//! the selection. Offsets are bytes. Nothing here is asked for pasted text.

mod xml;

#[cfg(test)]
mod tests;

const STEP: &str = "  ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Language {
    Json,
    Graphql,
    Xml,
    Text,
}

impl Language {
    /// Where brackets and quotes close themselves.
    fn pairs(self) -> bool {
        matches!(self, Self::Json | Self::Graphql)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Return,
    Tab,
    Backtab,
    Backspace,
    Char(char),
}

/// The bytes `from..to` give way to `insert`, then the selection is as said.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) insert: String,
    pub(crate) anchor: usize,
    pub(crate) caret: usize,
}

impl Change {
    fn at(from: usize, to: usize, insert: impl Into<String>, caret: usize) -> Self {
        Self {
            from,
            to,
            insert: insert.into(),
            anchor: caret,
            caret,
        }
    }

    pub(crate) fn applied(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.from], self.insert, &text[self.to..])
    }
}

fn boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

fn closer(opener: char) -> Option<char> {
    match opener {
        '{' => Some('}'),
        '[' => Some(']'),
        '"' => Some('"'),
        _ => None,
    }
}

/// Whether `at` is inside a quoted string of its line.
fn in_string(text: &str, at: usize) -> bool {
    let mut inside = false;
    let mut escaped = false;
    for c in text[line_start(text, at)..at].chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if inside => escaped = true,
            '"' => inside = !inside,
            _ => {}
        }
    }
    inside
}

/// More closers than openers outside strings: one more `}` then adds nothing to step over.
fn unmatched(text: &str, opener: char, close: char) -> bool {
    let (mut open, mut inside, mut escaped) = (0i64, false, false);
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if inside => escaped = true,
            '"' => inside = !inside,
            '\n' => inside = false,
            c if !inside && c == opener => open += 1,
            c if !inside && c == close => open -= 1,
            _ => {}
        }
    }
    open > 0
}

fn new_line(text: &str, from: usize, to: usize, language: Language) -> Change {
    let before = &text[..from];
    let line = &before[line_start(text, from)..];
    let indent: String = line
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let last = before.chars().next_back();
    let next = text[to..].chars().next();
    let opened = matches!(last, Some('{' | '[' | '('));
    let pair = matches!(
        (last, next),
        (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')'))
    );
    let element = language == Language::Xml && xml::opens(before);
    if pair || (element && text[to..].starts_with("</")) {
        let inner = format!("\n{indent}{STEP}");
        let caret = from + inner.len();
        return Change::at(from, to, format!("{inner}\n{indent}"), caret);
    }
    let more = if opened || element { STEP } else { "" };
    let insert = format!("\n{indent}{more}");
    let caret = from + insert.len();
    Change::at(from, to, insert, caret)
}

/// Every line the selection touches, one step in or out.
fn shift(text: &str, anchor: usize, caret: usize, out: bool) -> Change {
    let (low, high) = (anchor.min(caret), anchor.max(caret));
    let start = line_start(text, low);
    // a selection that ends where a line begins does not touch that line
    let last = if high > low && text[..high].ends_with('\n') {
        high - 1
    } else {
        high
    };
    let end = text[last..].find('\n').map_or(text.len(), |n| last + n);
    let mut lines = String::new();
    let mut at = start;
    let (mut new_low, mut new_high) = (low, high);
    for (number, line) in text[start..end].split('\n').enumerate() {
        if number > 0 {
            lines.push('\n');
        }
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let removed = match () {
            () if !out => 0,
            () if line.starts_with('\t') => 1,
            () => spaces.min(STEP.len()),
        };
        let added = if out || line.is_empty() { "" } else { STEP };
        lines.push_str(added);
        lines.push_str(&line[removed..]);
        for (from, to) in [(low, &mut new_low), (high, &mut new_high)] {
            // an end at the start of a line stays there, so the indent is selected too
            if from > at {
                let inside = (from - at).min(removed);
                *to = *to + added.len() - inside;
            }
        }
        at += line.len() + 1;
    }
    let (anchor, caret) = if anchor <= caret {
        (new_low, new_high)
    } else {
        (new_high, new_low)
    };
    Change {
        from: start,
        to: end,
        insert: lines,
        anchor,
        caret,
    }
}

fn wrapped(text: &str, from: usize, to: usize, open: char, close: char) -> Change {
    let held = &text[from..to];
    let start = from + open.len_utf8();
    Change {
        from,
        to,
        insert: format!("{open}{held}{close}"),
        anchor: start,
        caret: start + held.len(),
    }
}

fn typed(text: &str, anchor: usize, caret: usize, c: char, language: Language) -> Option<Change> {
    let (from, to) = (anchor.min(caret), anchor.max(caret));
    let next = text[to..].chars().next();
    if language == Language::Xml && from == to {
        return xml::typed(text, from, c);
    }
    if !language.pairs() {
        return None;
    }
    if from != to {
        return closer(c).map(|close| wrapped(text, from, to, c, close));
    }
    let inside = in_string(text, from);
    // typing what is already there steps over it
    let over = next == Some(c)
        && match c {
            '"' => inside,
            '}' => !inside && !unmatched(text, '{', '}'),
            ']' => !inside && !unmatched(text, '[', ']'),
            _ => false,
        };
    if over {
        return Some(Change::at(from, from, "", from + 1));
    }
    let close = closer(c)?;
    let room = next.is_none_or(|n| n.is_whitespace() || ",:}]".contains(n));
    let previous = text[..from].chars().next_back();
    let word = c == '"' && previous.is_some_and(|p| p.is_alphanumeric() || p == '\\' || p == '"');
    (!inside && room && !word).then(|| Change::at(from, from, format!("{c}{close}"), from + 1))
}

/// What the key does instead of what the field would do. `None` leaves it to the field.
pub(crate) fn typing(
    text: &str,
    anchor: usize,
    caret: usize,
    key: Key,
    language: Language,
) -> Option<Change> {
    let (anchor, caret) = (boundary(text, anchor), boundary(text, caret));
    let (from, to) = (anchor.min(caret), anchor.max(caret));
    match key {
        Key::Return => Some(new_line(text, from, to, language)),
        Key::Tab if from == to => Some(Change::at(from, to, STEP, from + STEP.len())),
        Key::Tab => Some(shift(text, anchor, caret, false)),
        Key::Backtab => Some(shift(text, anchor, caret, true)),
        Key::Backspace => {
            let open = text[..from].chars().next_back()?;
            let pair = language.pairs()
                && from == to
                && closer(open).is_some_and(|close| text[to..].starts_with(close));
            // two quotes side by side may end one string and begin the next
            let pair = pair && (open != '"' || !in_string(text, from - 1));
            pair.then(|| Change::at(from - 1, from + 1, "", from - 1))
        }
        Key::Char(c) => typed(text, anchor, caret, c, language),
    }
}
