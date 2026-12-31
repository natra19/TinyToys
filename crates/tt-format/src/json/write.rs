//! Beautify and minify by rewriting the whitespace between tokens.

use std::sync::atomic::{AtomicBool, Ordering};

use super::lexer::{Kind, Lexer, Token};
use crate::Error;
use crate::output::Output;

/// Whether the text has a comment, as far as it can be read.
pub(crate) fn has_comments(source: &str) -> bool {
    let mut lexer = Lexer::new(source);
    while let Ok(Some(token)) = lexer.next_token() {
        if token.is_comment() {
            return true;
        }
    }
    false
}

struct Writer<'a> {
    source: &'a str,
    line_break: &'a str,
    out: Output,
    depth: usize,
    /// The next token starts a new line.
    pending_line: bool,
    previous: Option<Kind>,
}

/// Rewrites valid JSON or JSONC. `indent` of `None` minifies.
pub(crate) fn write(
    source: &str,
    indent: Option<&str>,
    line_break: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let mut writer = Writer {
        source,
        line_break,
        out: Output::new(),
        depth: 0,
        pending_line: false,
        previous: None,
    };
    let mut lexer = Lexer::new(source);
    let mut count = 0_u32;
    while let Some(token) = lexer.next_token()? {
        count = count.wrapping_add(1);
        if count.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match indent {
            Some(indent) => writer.beautify(token, indent)?,
            None => writer.minify(token)?,
        }
        writer.previous = Some(token.kind);
    }
    if indent.is_some() && source.ends_with(['\r', '\n']) {
        writer.out.push(line_break)?;
    }
    Ok(writer.out.finish())
}

impl Writer<'_> {
    fn minify(&mut self, token: Token) -> Result<(), Error> {
        self.out.push(token.text(self.source))?;
        if token.kind == Kind::LineComment {
            self.out.push(self.line_break)?;
        }
        Ok(())
    }

    fn beautify(&mut self, token: Token, indent: &str) -> Result<(), Error> {
        match token.kind {
            Kind::CloseObject | Kind::CloseArray => {
                self.depth = self.depth.saturating_sub(1);
                let empty = matches!(self.previous, Some(Kind::OpenObject | Kind::OpenArray));
                self.pending_line = !empty;
                self.start(token, indent)?;
            }
            Kind::OpenObject | Kind::OpenArray => {
                self.start(token, indent)?;
                self.depth += 1;
                self.pending_line = true;
            }
            Kind::Comma => {
                // A line comment would swallow a comma written on its line.
                self.pending_line = self.previous == Some(Kind::LineComment);
                self.start(token, indent)?;
                self.pending_line = true;
            }
            Kind::Colon => {
                self.pending_line = self.previous == Some(Kind::LineComment);
                self.start(token, indent)?;
            }
            Kind::LineComment | Kind::BlockComment => self.comment(token, indent)?,
            _ => self.start(token, indent)?,
        }
        Ok(())
    }

    /// Writes a token after the break or space that belongs before it.
    fn start(&mut self, token: Token, indent: &str) -> Result<(), Error> {
        if self.pending_line {
            self.out.line(self.line_break, indent, self.depth)?;
            self.pending_line = false;
        } else if matches!(self.previous, Some(Kind::Colon | Kind::BlockComment))
            && !matches!(token.kind, Kind::Comma | Kind::Colon)
        {
            self.out.push(" ")?;
        }
        self.out.push(token.text(self.source))
    }

    /// A comment stays on its line, or before the same token.
    fn comment(&mut self, token: Token, indent: &str) -> Result<(), Error> {
        if !token.line_before && !self.out.is_empty() {
            if self.previous != Some(Kind::LineComment) {
                self.out.push(" ")?;
            }
            self.out.push(token.text(self.source))?;
        } else {
            if !self.out.is_empty() {
                self.out.line(self.line_break, indent, self.depth)?;
            }
            self.out.push(token.text(self.source))?;
            self.pending_line = true;
        }
        self.pending_line |= token.kind == Kind::LineComment;
        Ok(())
    }
}
