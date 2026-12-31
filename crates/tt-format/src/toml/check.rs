//! The depth check before parsing and the layout-only check after formatting.

use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use toml_edit::{DocumentMut, Item, Table, Value};
use toml_parser::Source;
use toml_parser::lexer::TokenKind;

use crate::guard::Estimate;
use crate::{Error, MAX_DEPTH, MAX_TOML_DEPTH};

/// Linear: brackets outside strings and comments, plus the parts of a dotted key.
pub(super) fn depth(text: &str, width: usize, cancel: &AtomicBool) -> Result<(), Error> {
    let mut brackets = 0_usize;
    let mut dots = 0_usize;
    let mut estimate = Estimate::default();
    for (index, token) in Source::new(text).lex().enumerate() {
        if index.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match token.kind() {
            TokenKind::LeftSquareBracket | TokenKind::LeftCurlyBracket => {
                brackets += 1;
                dots = 0;
            }
            TokenKind::RightSquareBracket | TokenKind::RightCurlyBracket => {
                brackets = brackets.saturating_sub(1);
                dots = 0;
            }
            TokenKind::Dot => dots += 1,
            TokenKind::Equals | TokenKind::Comma | TokenKind::Newline => dots = 0,
            _ => {}
        }
        if brackets > MAX_TOML_DEPTH {
            return Err(Error::TooDeep(MAX_TOML_DEPTH));
        }
        if brackets + dots > MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        estimate.boundary(brackets, width)?;
    }
    Ok(())
}

pub(super) fn comments(text: &str) -> Vec<&str> {
    Source::new(text)
        .lex()
        .filter(|token| token.kind() == TokenKind::Comment)
        .filter_map(|token| text.get(token.span().start()..token.span().end()))
        .map(str::trim_end)
        .collect()
}

/// Keys, kinds and values in order, without any layout.
pub(super) fn data(document: &DocumentMut) -> String {
    let mut out = String::new();
    table(&mut out, document.as_table());
    out
}

fn table(out: &mut String, table_: &Table) {
    out.push('{');
    for (key, value) in table_ {
        let _ = write!(out, "{key:?}=");
        item(out, value);
    }
    out.push('}');
}

fn item(out: &mut String, item_: &Item) {
    match item_ {
        Item::None => out.push('-'),
        Item::Value(found) => value(out, found),
        Item::Table(found) => table(out, found),
        Item::ArrayOfTables(found) => {
            out.push('*');
            found.iter().for_each(|entry| table(out, entry));
            out.push(';');
        }
    }
}

fn value(out: &mut String, value_: &Value) {
    // The type letter keeps `1` apart from `"1"`.
    let _ = match value_ {
        Value::String(found) => write!(out, "s{:?}", found.value()),
        Value::Integer(found) => write!(out, "i{}", found.value()),
        Value::Float(found) => write!(out, "f{}", found.value().to_bits()),
        Value::Boolean(found) => write!(out, "b{}", found.value()),
        Value::Datetime(found) => write!(out, "d{}", found.value()),
        Value::Array(found) => {
            out.push('[');
            found.iter().for_each(|entry| value(out, entry));
            out.push(']');
            Ok(())
        }
        Value::InlineTable(found) => {
            out.push('(');
            for (key, entry) in found {
                let _ = write!(out, "{key:?}=");
                value(out, entry);
            }
            out.push(')');
            Ok(())
        }
    };
}
