//! The grammar, checked without recursion.

use std::sync::atomic::{AtomicBool, Ordering};

use super::lexer::{Kind, Lexer, Token, error_at};
use crate::{Error, MAX_JSON_DEPTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// No comments, no trailing commas.
    Json,
    /// Both allowed.
    Jsonc,
}

/// One part of the structure; commas, colons and comments are not reported.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Open(Token),
    Close(Token),
    Key(Token),
    Scalar(Token),
}

/// What may come next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    Value,
    /// The first item of an array, or `]`.
    FirstItem,
    /// The first key of an object, or `}`.
    FirstKey,
    Key,
    Colon,
    /// `,` or the closing bracket.
    Separator,
    End,
}

struct Walker<'a, 'f> {
    source: &'a str,
    dialect: Dialect,
    /// `true` for each open object, `false` for each open array.
    open: Vec<bool>,
    expect: Expect,
    /// The offset of the comma just read.
    comma: Option<usize>,
    emit: &'f mut dyn FnMut(Event) -> Result<(), Error>,
}

/// Calls `emit` for every part of a valid document; stops at the first error.
pub(crate) fn walk(
    source: &str,
    dialect: Dialect,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Event) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut walker = Walker {
        source,
        dialect,
        open: Vec::new(),
        expect: Expect::Value,
        comma: None,
        emit,
    };
    let mut lexer = Lexer::new(source);
    let mut count = 0_u32;
    while let Some(token) = lexer.next_token()? {
        count = count.wrapping_add(1);
        if count.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if !token.is_comment() {
            walker.accept(token)?;
        } else if dialect == Dialect::Json {
            return Err(walker.error(token.start, "comments aren't allowed in JSON"));
        }
    }
    if walker.expect != Expect::End {
        return Err(walker.error(source.len(), "unexpected end of input"));
    }
    Ok(())
}

impl Walker<'_, '_> {
    fn error(&self, offset: usize, reason: &str) -> Error {
        error_at(self.source, offset, reason)
    }

    fn accept(&mut self, token: Token) -> Result<(), Error> {
        match (self.expect, token.kind) {
            (Expect::End, _) => Err(self.error(token.start, "unexpected text after the value")),
            (Expect::Colon, Kind::Colon) => {
                self.expect = Expect::Value;
                Ok(())
            }
            (Expect::Colon, _) => Err(self.error(token.start, "expected ':'")),
            (Expect::Separator, Kind::Comma) => {
                self.comma = Some(token.start);
                let object = self.open.last() == Some(&true);
                self.expect = if object { Expect::Key } else { Expect::Value };
                Ok(())
            }
            (_, Kind::CloseObject | Kind::CloseArray) => self.close(token),
            (Expect::Separator, _) => {
                let object = self.open.last() == Some(&true);
                let reason = if object {
                    "expected ',' or '}'"
                } else {
                    "expected ',' or ']'"
                };
                Err(self.error(token.start, reason))
            }
            (Expect::Key | Expect::FirstKey, Kind::String) => {
                self.comma = None;
                self.expect = Expect::Colon;
                (self.emit)(Event::Key(token))
            }
            (Expect::Key | Expect::FirstKey, _) => {
                Err(self.error(token.start, "expected a key in quotes"))
            }
            (Expect::Value | Expect::FirstItem, _) => self.value(token),
        }
    }

    fn value(&mut self, token: Token) -> Result<(), Error> {
        self.comma = None;
        match token.kind {
            Kind::OpenObject | Kind::OpenArray => {
                if self.open.len() >= MAX_JSON_DEPTH {
                    return Err(Error::TooDeep(MAX_JSON_DEPTH));
                }
                let object = token.kind == Kind::OpenObject;
                self.open.push(object);
                self.expect = if object {
                    Expect::FirstKey
                } else {
                    Expect::FirstItem
                };
                (self.emit)(Event::Open(token))
            }
            Kind::String | Kind::Number | Kind::True | Kind::False | Kind::Null => {
                self.after_value();
                (self.emit)(Event::Scalar(token))
            }
            _ => Err(self.error(token.start, "expected a value")),
        }
    }

    fn close(&mut self, token: Token) -> Result<(), Error> {
        let object = token.kind == Kind::CloseObject;
        let empty = matches!(self.expect, Expect::FirstKey | Expect::FirstItem);
        let after_comma = self.comma.is_some();
        let fits = self.open.last() == Some(&object)
            && (empty || after_comma || self.expect == Expect::Separator);
        if !fits {
            let reason = match self.expect {
                Expect::Value => "expected a value",
                _ => "unexpected closing bracket",
            };
            return Err(self.error(token.start, reason));
        }
        if let Some(comma) = self.comma.take()
            && self.dialect == Dialect::Json
        {
            return Err(self.error(comma, "trailing comma"));
        }
        self.open.pop();
        self.after_value();
        (self.emit)(Event::Close(token))
    }

    fn after_value(&mut self) {
        self.expect = if self.open.is_empty() {
            Expect::End
        } else {
            Expect::Separator
        };
    }
}
