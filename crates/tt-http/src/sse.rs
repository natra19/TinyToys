//! Server-sent events: an incremental parser of `text/event-stream`, as the WHATWG HTML
//! standard describes it, with limits. It takes the decoded body in chunks of any size.

/// The most bytes of data (and of one line) an event may hold; larger ones are dropped.
pub const MAX_EVENT: usize = 1024 * 1024;
/// The longest `event` or `id` value; longer ones are ignored.
pub const MAX_FIELD: usize = 4 * 1024;
/// The most events of one stream.
pub const MAX_EVENTS: u64 = 1_000_000;

const BOM: &[u8] = "\u{feff}".as_bytes();

#[derive(Clone, PartialEq, Eq)]
pub struct Event {
    /// The `event` field, `message` without one.
    pub event: String,
    /// The `data` lines, joined with LF.
    pub data: String,
    /// The last `id` seen on the stream.
    pub id: String,
}

/// A server's data may hold tokens.
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Event({} bytes)", self.data.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Event(Event),
    /// An event over [`MAX_EVENT`] was dropped.
    Oversized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The stream holds too many events.")]
pub struct TooManyEvents;

/// One per stream. What is still unfinished when the stream ends is discarded, so there is no
/// `finish`.
#[derive(Default)]
pub struct Parser {
    line: Vec<u8>,
    /// The current line is over the limit; its rest is thrown away.
    long_line: bool,
    /// The last line ended with CR, so a following LF belongs to it.
    after_cr: bool,
    /// The first line, which may start with a byte order mark, is behind.
    started: bool,
    data: String,
    event: String,
    id: String,
    retry: Option<u64>,
    oversized: bool,
    events: u64,
}

impl Parser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Events dispatched so far, dropped ones included.
    pub fn events(&self) -> u64 {
        self.events
    }

    /// The last `retry` value in milliseconds. Nothing reconnects; it is only shown.
    pub fn retry(&self) -> Option<u64> {
        self.retry
    }

    /// After an error nothing more is dispatched.
    pub fn push(
        &mut self,
        mut chunk: &[u8],
        sink: &mut dyn FnMut(Item),
    ) -> Result<(), TooManyEvents> {
        while !chunk.is_empty() {
            if std::mem::take(&mut self.after_cr) && chunk[0] == b'\n' {
                chunk = &chunk[1..];
                continue;
            }
            let end = chunk.iter().position(|&b| b == b'\r' || b == b'\n');
            self.extend(&chunk[..end.unwrap_or(chunk.len())]);
            let Some(end) = end else {
                return Ok(());
            };
            self.after_cr = chunk[end] == b'\r';
            chunk = &chunk[end + 1..];
            self.end_line(sink)?;
        }
        Ok(())
    }

    fn extend(&mut self, bytes: &[u8]) {
        // Room for the field name and the mark beside the data.
        let room = (MAX_EVENT + 16).saturating_sub(self.line.len());
        self.long_line |= bytes.len() > room;
        self.line.extend_from_slice(&bytes[..bytes.len().min(room)]);
    }

    fn end_line(&mut self, sink: &mut dyn FnMut(Item)) -> Result<(), TooManyEvents> {
        let mut line = std::mem::take(&mut self.line);
        let long = std::mem::take(&mut self.long_line);
        let mut text = line.as_slice();
        if !std::mem::replace(&mut self.started, true) {
            text = text.strip_prefix(BOM).unwrap_or(text);
        }
        if text.is_empty() {
            self.dispatch(sink)?;
        } else if long {
            // A long comment costs nothing; anything else makes the event incomplete.
            self.oversized |= text[0] != b':';
        } else {
            self.field(text);
        }
        line.clear();
        // A huge line must not keep its memory.
        line.shrink_to(64 * 1024);
        self.line = line;
        Ok(())
    }

    fn field(&mut self, line: &[u8]) {
        // CR and LF are never part of a longer UTF-8 sequence, so a line decodes by itself.
        let line = String::from_utf8_lossy(line);
        let (name, value) = match line.split_once(':') {
            Some((name, value)) => (name, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match name {
            "data" if !self.oversized => {
                if self.data.len() + value.len() > MAX_EVENT {
                    self.oversized = true;
                    self.data = String::new();
                } else {
                    self.data.push_str(value);
                    self.data.push('\n');
                }
            }
            "event" if value.len() <= MAX_FIELD => value.clone_into(&mut self.event),
            "id" if value.len() <= MAX_FIELD && !value.contains('\0') => {
                value.clone_into(&mut self.id);
            }
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                self.retry = Some(value.parse().unwrap_or(u64::MAX));
            }
            // A comment has an empty name.
            _ => {}
        }
    }

    fn dispatch(&mut self, sink: &mut dyn FnMut(Item)) -> Result<(), TooManyEvents> {
        let oversized = std::mem::take(&mut self.oversized);
        let mut data = std::mem::take(&mut self.data);
        let event = std::mem::take(&mut self.event);
        if data.is_empty() && !oversized {
            return Ok(());
        }
        if self.events >= MAX_EVENTS {
            return Err(TooManyEvents);
        }
        self.events += 1;
        if oversized {
            sink(Item::Oversized);
            return Ok(());
        }
        data.pop();
        sink(Item::Event(Event {
            event: if event.is_empty() {
                "message".to_owned()
            } else {
                event
            },
            data,
            id: self.id.clone(),
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
