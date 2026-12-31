//! Stands a placeholder in for what `sqlformat` must not look into, and puts it back.

use std::ops::Range;

use super::tokens::{Kind, Token};

/// Longer than `sqlformat`'s inline limit, so a longer literal lays out the same.
const PADDED: usize = 60;

pub(super) struct Masked<'a> {
    pub(super) text: String,
    /// Each placeholder and what it stands for, in order.
    parts: Vec<(String, &'a str)>,
}

pub(super) fn mask<'a>(source: &'a str, tokens: &[Token]) -> Masked<'a> {
    let lower = source.to_ascii_lowercase();
    let mut prefix = String::from("ttzq");
    while lower.contains(&prefix) {
        prefix.push('q');
    }
    let mut masked = Masked {
        text: String::with_capacity(source.len()),
        parts: Vec::new(),
    };
    let mut at = 0;
    for token in tokens.iter().filter(|t| hidden(source, t)) {
        let Range { start, end } = token.range;
        let number = masked.parts.len();
        let mut stand_in = format!("{prefix}{number}z");
        // Braces must not grow: `{a}` is one word to the formatter.
        let wanted = match &source[start..end] {
            "{" | "}" => 0,
            _ => (end - start).min(PADDED),
        };
        stand_in.extend(std::iter::repeat_n(
            '_',
            wanted.saturating_sub(stand_in.len()),
        ));
        if token.kind == Kind::BlockComment {
            stand_in = format!("/*{stand_in}*/");
        }
        masked.text.push_str(&source[at..start]);
        masked.text.push_str(&stand_in);
        masked.parts.push((stand_in, &source[start..end]));
        at = end;
    }
    masked.text.push_str(&source[at..]);
    masked
}

fn hidden(source: &str, token: &Token) -> bool {
    let text = &source[token.range.clone()];
    match token.kind {
        Kind::Literal | Kind::BlockComment | Kind::TempName => true,
        // `0x1F` would come back as `0 x1F`.
        Kind::Word => ["0x", "0X", "0b", "0B"].iter().any(|p| text.starts_with(p)),
        Kind::Symbol => matches!(text, "{" | "}"),
        Kind::Variable | Kind::LineComment => false,
    }
}

impl Masked<'_> {
    /// `None` if a placeholder did not come through whole and in order.
    pub(super) fn restore(&self, formatted: &str) -> Option<String> {
        let mut out = String::with_capacity(formatted.len());
        let mut rest = formatted;
        for (stand_in, original) in &self.parts {
            let at = rest.find(stand_in.as_str())?;
            out.push_str(&rest[..at]);
            out.push_str(original);
            rest = &rest[at + stand_in.len()..];
        }
        out.push_str(rest);
        Some(out)
    }
}
