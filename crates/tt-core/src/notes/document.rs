//! The note file: front matter and body. Whatever is not changed is written back byte for byte.

use std::fmt;

use super::{DEFAULT_TEXT_SIZE, MAX_TEXT_SIZE, MIN_TEXT_SIZE, NoteColor};
use crate::convert::LocalTime;

#[cfg(test)]
mod tests;

const BOM: char = '\u{FEFF}';
const EMPTY_FRONT_MATTER: &str = "---\r\n---\r\n";

/// Front matter of a note. Unknown keys and the original spelling of the known ones are kept.
#[derive(Clone, PartialEq, Eq)]
pub struct Meta {
    pub created: Option<LocalTime>,
    pub color: NoteColor,
    /// 12 to 24.
    pub text_size: u8,
    /// Set while the note is in Trash.
    pub deleted: Option<LocalTime>,
    bom: bool,
    source: Option<FrontMatter>,
}

/// The front matter as read. Every line keeps its line ending.
#[derive(Clone, PartialEq, Eq)]
struct FrontMatter {
    open: String,
    lines: Vec<String>,
    close: String,
}

impl Default for Meta {
    fn default() -> Self {
        Meta {
            created: None,
            color: NoteColor::default(),
            text_size: DEFAULT_TEXT_SIZE,
            deleted: None,
            bom: false,
            source: None,
        }
    }
}

impl Meta {
    /// Front matter of a new note.
    pub fn new(created: LocalTime, color: NoteColor, text_size: u8) -> Meta {
        Meta {
            created: Some(created),
            color,
            text_size: text_size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE),
            ..Meta::default()
        }
    }
}

impl fmt::Debug for Meta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Meta")
            .field("color", &self.color)
            .field("text_size", &self.text_size)
            .field("deleted", &self.deleted.is_some())
            .finish_non_exhaustive()
    }
}

/// A note: its settings and its Markdown source.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub meta: Meta,
    pub body: String,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Document")
            .field("meta", &self.meta)
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

impl Document {
    /// Never fails: text without front matter is all body.
    pub fn parse(text: &str) -> Document {
        let (bom, text) = match text.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let mut meta = Meta {
            bom,
            ..Meta::default()
        };
        let body = match split_front_matter(text) {
            Some((front, body)) => {
                read_values(&mut meta, &front.lines);
                meta.source = Some(front);
                body
            }
            None => text,
        };
        Document {
            meta,
            body: body.to_owned(),
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::with_capacity(self.body.len() + 128);
        if self.meta.bom {
            out.push(BOM);
        }
        match &self.meta.source {
            Some(front) => write_front_matter(&mut out, &self.meta, front),
            None => {
                let front = self.generated_front_matter();
                match front {
                    Some(front) => write_front_matter(&mut out, &self.meta, &front),
                    // The body alone would be read back as front matter.
                    None if split_front_matter(&self.body).is_some() => {
                        out.push_str(EMPTY_FRONT_MATTER);
                    }
                    None => {}
                }
            }
        }
        out.push_str(&self.body);
        out
    }

    /// An empty front matter to fill, when the settings need one.
    fn generated_front_matter(&self) -> Option<FrontMatter> {
        let meta = &self.meta;
        let plain = Meta {
            bom: meta.bom,
            ..Meta::default()
        };
        if *meta == plain {
            return None;
        }
        let ending = match self.body.find('\n') {
            Some(at) if !self.body[..at].ends_with('\r') => "\n",
            _ => "\r\n",
        };
        Some(FrontMatter {
            open: format!("---{ending}"),
            lines: Vec::new(),
            close: format!("---{ending}"),
        })
    }
}

fn split_front_matter(text: &str) -> Option<(FrontMatter, &str)> {
    let mut pieces = text.split_inclusive('\n');
    let open = pieces.next()?;
    if !is_fence(open) || !open.ends_with('\n') {
        return None;
    }
    let mut lines = Vec::new();
    let mut length = open.len();
    let mut has_key = false;
    for piece in pieces {
        length += piece.len();
        if is_fence(piece) {
            if !(has_key || lines.is_empty()) {
                return None;
            }
            let front = FrontMatter {
                open: open.to_owned(),
                lines,
                close: piece.to_owned(),
            };
            return Some((front, &text[length..]));
        }
        let line = content_of(piece);
        if key_value(line).is_some() {
            has_key = true;
        } else if !(line.trim().is_empty() || line.starts_with([' ', '\t', '#', '-'])) {
            return None;
        }
        lines.push(piece.to_owned());
    }
    None
}

fn is_fence(piece: &str) -> bool {
    content_of(piece).trim_end() == "---"
}

fn content_of(piece: &str) -> &str {
    let piece = piece.strip_suffix('\n').unwrap_or(piece);
    piece.strip_suffix('\r').unwrap_or(piece)
}

fn key_value(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    let is_key = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        && (value.is_empty() || value.starts_with([' ', '\t']));
    is_key.then(|| {
        let value = value.trim();
        let unquoted = ['"', '\'']
            .iter()
            .find_map(|q| value.strip_prefix(*q).and_then(|v| v.strip_suffix(*q)));
        (key, unquoted.unwrap_or(value))
    })
}

/// The first line of each known key wins.
fn read_values(meta: &mut Meta, lines: &[String]) {
    let value = |name: &str| {
        lines
            .iter()
            .filter_map(|l| key_value(content_of(l)))
            .find_map(|(key, value)| (key == name).then_some(value))
    };
    meta.created = value("created").and_then(parse_time);
    meta.deleted = value("deleted").and_then(parse_time);
    if let Some(color) = value("color").and_then(NoteColor::from_key) {
        meta.color = color;
    }
    if let Some(size) = value("text_size").and_then(|v| v.parse::<u8>().ok()) {
        meta.text_size = size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
    }
}

/// Writes `front`, replacing only the lines of values that differ from what was read.
fn write_front_matter(out: &mut String, meta: &Meta, front: &FrontMatter) {
    let mut read = Meta::default();
    read_values(&mut read, &front.lines);
    let changes: [(&str, bool, Option<String>); 4] = [
        (
            "created",
            meta.created != read.created,
            meta.created.map(format_time),
        ),
        (
            "color",
            meta.color != read.color,
            Some(meta.color.key().to_owned()),
        ),
        (
            "text_size",
            meta.text_size != read.text_size,
            Some(meta.text_size.to_string()),
        ),
        (
            "deleted",
            meta.deleted != read.deleted,
            meta.deleted.map(format_time),
        ),
    ];
    let generated = front.lines.is_empty() && meta.source.is_none();
    let ending = &front.open[content_of(&front.open).len()..];
    let mut written = [false; 4];
    out.push_str(&front.open);
    for line in &front.lines {
        let key = key_value(content_of(line)).map(|(key, _)| key);
        match changes.iter().position(|c| c.1 && Some(c.0) == key) {
            None => out.push_str(line),
            Some(i) => {
                if let (false, Some(value)) = (written[i], &changes[i].2) {
                    push_key(out, changes[i].0, value, &line[content_of(line).len()..]);
                }
                written[i] = true;
            }
        }
    }
    for (i, (name, changed, value)) in changes.iter().enumerate() {
        // A generated front matter lists colour and size even when they are the defaults.
        let wanted = *changed || (generated && matches!(*name, "color" | "text_size"));
        if let (true, false, Some(value)) = (wanted, written[i], value) {
            push_key(out, name, value, ending);
        }
    }
    out.push_str(&front.close);
}

fn push_key(out: &mut String, key: &str, value: &str, ending: &str) {
    out.push_str(key);
    out.push_str(": ");
    out.push_str(value);
    out.push_str(ending);
}

fn format_time(t: LocalTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// `yyyy-MM-ddTHH:mm:ss`; a space may stand for the `T`.
fn parse_time(value: &str) -> Option<LocalTime> {
    let bytes = value.as_bytes();
    let shape = bytes.len() == 19
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => matches!(b, b'T' | b' '),
            13 | 16 => *b == b':',
            _ => b.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let two = |at: usize| value[at..at + 2].parse::<u8>().ok();
    let time = LocalTime {
        year: value[..4].parse().ok()?,
        month: two(5)?,
        day: two(8)?,
        hour: two(11)?,
        minute: two(14)?,
        second: two(17)?,
    };
    let valid = (1..=12).contains(&time.month)
        && (1..=31).contains(&time.day)
        && time.hour < 24
        && time.minute < 60
        && time.second < 60;
    valid.then_some(time)
}
