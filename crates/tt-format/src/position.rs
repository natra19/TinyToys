//! Byte offsets to 1-based line and character column.
//!
//! Line breaks are `\n` and `\r\n`, as in the viewer; a lone `\r` is an ordinary character.

#[cfg(test)]
mod tests;

/// A place in a text, both 1-based; the column counts characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Finds positions for offsets given in ascending order, in one pass over the text.
pub(crate) struct Cursor<'a> {
    text: &'a str,
    offset: usize,
    position: Position,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Cursor {
            text,
            offset: 0,
            position: Position { line: 1, column: 1 },
        }
    }

    /// The position of byte `offset`, rounded down to a character boundary.
    pub(crate) fn at(&mut self, offset: usize) -> Position {
        let mut end = offset.min(self.text.len());
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        if end < self.offset {
            *self = Cursor::new(self.text);
        }
        let bytes = self.text.as_bytes();
        for &byte in bytes.iter().take(end).skip(self.offset) {
            if byte == b'\n' {
                self.position.line += 1;
                self.position.column = 1;
            } else if byte & 0xC0 != 0x80 {
                self.position.column += 1;
            }
        }
        self.offset = end;
        self.position
    }
}

/// The position of byte `offset` in `text`. Also for "Go to error" of crates that report bytes.
#[must_use]
pub fn position(text: &str, offset: usize) -> Position {
    Cursor::new(text).at(offset)
}
