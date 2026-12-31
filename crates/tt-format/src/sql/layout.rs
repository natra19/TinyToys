//! Whether a formatter changed layout only: the same tokens, and whitespace added or removed
//! only where that is known to be harmless.

use super::tokens::{Kind, Token};

/// Comparison, arithmetic, concatenation and JSON access. Not `%`: `%s` is a placeholder.
const PLAIN: [&str; 15] = [
    "=", "<", ">", "<=", ">=", "<>", "!=", "+", "-", "*", "/", "||", "->", "->>", ":=",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gap {
    None,
    Space,
    Break,
}

struct Text<'a> {
    text: &'a str,
    tokens: &'a [Token],
}

impl Text<'_> {
    fn gap(&self, index: usize) -> Gap {
        let between = &self.text[self.tokens[index - 1].range.end..self.tokens[index].range.start];
        if between.is_empty() {
            Gap::None
        } else if between.contains('\n') {
            Gap::Break
        } else {
            Gap::Space
        }
    }

    fn word(&self, index: usize) -> &str {
        self.tokens[index].text(self.text)
    }

    fn is_operand(&self, index: usize) -> bool {
        matches!(
            self.tokens[index].kind,
            Kind::Word | Kind::Variable | Kind::TempName | Kind::Literal
        )
    }

    fn is_bracket(&self, index: usize) -> bool {
        matches!(self.word(index), "(" | ")" | "," | ";")
    }

    /// A plain operator between two operands, spaced alike on both sides.
    fn is_binary(&self, index: usize) -> bool {
        PLAIN.contains(&self.word(index))
            && index > 0
            && index + 1 < self.tokens.len()
            && (self.is_operand(index - 1) || self.word(index - 1) == ")")
            && (self.is_operand(index + 1) || self.word(index + 1) == "(")
            && (self.gap(index) == Gap::None) == (self.gap(index + 1) == Gap::None)
    }

    /// `(*)`.
    fn is_star(&self, index: usize) -> bool {
        index > 0
            && index + 1 < self.tokens.len()
            && self.word(index) == "*"
            && self.word(index - 1) == "("
            && self.word(index + 1) == ")"
    }

    /// Whether whitespace may appear or disappear before token `index`.
    fn may_change(&self, index: usize) -> bool {
        let (left, right) = (index - 1, index);
        // Every dialect reads these two as comments, spaced or not.
        let comment =
            |i: usize| self.tokens[i].kind == Kind::BlockComment || self.word(i).starts_with("--");
        if comment(right) || self.tokens[left].kind == Kind::BlockComment {
            return true;
        }
        let beside_bracket = |other: usize| {
            self.is_operand(other)
                || self.is_bracket(other)
                || self.is_binary(other)
                || self.is_star(other)
        };
        (self.is_bracket(left) && beside_bracket(right))
            || (self.is_bracket(right) && beside_bracket(left))
            || self.is_binary(left)
            || self.is_binary(right)
    }

    /// Tokens after which the line breaks of their line carry meaning: `//` comments, psql
    /// commands, and `GO <n>`.
    fn locks_line(&self, index: usize) -> bool {
        let first = index == 0 || self.gap(index) == Gap::Break;
        match self.word(index) {
            "//" | "\\" => true,
            word => first && word.eq_ignore_ascii_case("go"),
        }
    }
}

pub(super) fn same(left: &str, lt: &[Token], right: &str, rt: &[Token]) -> bool {
    let source = Text {
        text: left,
        tokens: lt,
    };
    let result = Text {
        text: right,
        tokens: rt,
    };
    let same_tokens = lt.len() == rt.len()
        && lt
            .iter()
            .zip(rt)
            .all(|(a, b)| a.kind == b.kind && a.text(left) == b.text(right));
    if !same_tokens {
        return false;
    }
    let mut locked = !lt.is_empty() && source.locks_line(0);
    (1..lt.len()).all(|index| {
        let (was, is) = (source.gap(index), result.gap(index));
        let break_changed = (was == Gap::Break) != (is == Gap::Break);
        let locks = source.locks_line(index);
        let literals = lt[index - 1].kind == Kind::Literal && lt[index].kind == Kind::Literal;
        // A command that starts its line keeps starting it.
        let command = locks && was == Gap::Break && source.word(index) != "//";
        let kept = !(break_changed && (locked || literals || command))
            && !becomes_separator(&source, &result, index);
        locked = locks || (locked && was != Gap::Break);
        kept && ((was == Gap::None) == (is == Gap::None) || source.may_change(index))
    })
}

/// `go` alone on its line ends a batch, so a `go` that was not may not end up so.
fn becomes_separator(source: &Text<'_>, result: &Text<'_>, index: usize) -> bool {
    source.word(index).eq_ignore_ascii_case("go")
        && source.gap(index) != Gap::Break
        && result.gap(index) == Gap::Break
        && (index + 1 == result.tokens.len() || result.gap(index + 1) == Gap::Break)
}

pub(super) fn copies_from_stdin(text: &str, tokens: &[Token]) -> bool {
    let is = |token: &Token, word: &str| token.text(text).eq_ignore_ascii_case(word);
    tokens.iter().any(|t| is(t, "copy"))
        && tokens
            .windows(2)
            .any(|pair| is(&pair[0], "from") && is(&pair[1], "stdin"))
}
