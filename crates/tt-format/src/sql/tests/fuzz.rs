//! Random SQL-like text: nothing accepted may differ from its input, judged by a comparison
//! that shares no code with the formatter's own.

use super::*;

/// Pieces that must appear in an accepted result exactly as often as in the input.
const WHOLE: [&str; 24] = [
    "'a  b'",
    "'it''s'",
    "N'x'",
    "U&'x'",
    "$$ a  b $$",
    "[c d]",
    "\"e  f\"",
    "`g h`",
    "/* i\n j */",
    "%s",
    "${x}",
    "{{x}}",
    ":x",
    "@x",
    "?",
    "0x1F",
    "#temp.c",
    "E'\\''",
    "::",
    "->>",
    "<=",
    "!=",
    "||",
    "<->",
];

const PIECES: [&str; 43] = [
    "select", "from", "where", "and", "or", "case", "when", "then", "end", "join", "on", "go",
    "copy", "stdin", "union", "as", "a", "b.c", "1", "-1", "1e+5", "(", "(", ")", ")", ",", ",",
    ";", "=", "<", ">", "+", "-", "*", "/", "%", ".", "-- k (\n", "# l\n", "//", "\\", "&", "!",
];

const GAPS: [&str; 6] = ["", "", " ", " ", "\n", "  "];

/// Around these, whitespace may come and go.
const FREE: &str = "(),;=<>+-*/%|!";

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn sql(&mut self) -> String {
        let mut out = String::new();
        for _ in 0..1 + self.below(14) {
            if self.below(4) == 0 {
                // glued behind a word, `E'` would lose its meaning
                let piece = WHOLE[self.below(WHOLE.len())];
                if piece.starts_with("E'") && !out.ends_with(char::is_whitespace) {
                    out.push(' ');
                }
                out.push_str(piece);
            } else {
                out.push_str(PIECES[self.below(PIECES.len())]);
            }
            out.push_str(GAPS[self.below(GAPS.len())]);
        }
        // An unterminated quote only at the end: elsewhere it pairs with a later piece.
        if self.below(20) == 0 {
            out.push_str("'x  y");
        }
        out
    }
}

/// Each character that is not whitespace, and whether whitespace came before it.
fn characters(text: &str) -> Vec<(char, bool)> {
    let mut apart = false;
    let mut out = Vec::new();
    for c in text.chars() {
        if c.is_whitespace() {
            apart = true;
        } else {
            out.push((c, apart));
            apart = false;
        }
    }
    out
}

fn differs(source: &str, out: &str) -> Option<String> {
    let (was, is) = (characters(source), characters(out));
    if !was.iter().map(|c| c.0).eq(is.iter().map(|c| c.0)) {
        return Some("characters".to_owned());
    }
    for (index, pair) in was.windows(2).enumerate() {
        let free = FREE.contains(pair[0].0) || FREE.contains(pair[1].0);
        if !free && pair[1].1 != is[index + 1].1 {
            return Some(format!("spacing before {:?} at {}", pair[1].0, index + 1));
        }
    }
    WHOLE
        .iter()
        .filter(|p| !commented(source, p))
        .find(|p| source.matches(*p).count() != out.matches(*p).count())
        .map(|p| format!("piece {p:?}"))
}

/// An occurrence inside another comment is not the piece.
fn commented(source: &str, piece: &str) -> bool {
    piece.contains('\n')
        && source.match_indices(piece).any(|(at, _)| {
            let line = source[..at].rsplit('\n').next().unwrap_or_default();
            let open = source[..at]
                .rfind("/*")
                .is_some_and(|o| !source[o + 2..at].contains("*/"));
            open || line.contains("--") || line.contains('#')
        })
}

#[test]
fn no_accepted_result_differs_from_its_input() {
    let seconds: u64 = std::env::var("SQL_FUZZ_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let start = std::time::Instant::now();
    let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ seconds);
    let (mut tried, mut accepted) = (0_u64, 0_u64);
    while tried < 20_000 || start.elapsed().as_secs() < seconds {
        let source = random.sql();
        tried += 1;
        if let Ok(out) = formatted(&source) {
            accepted += 1;
            assert_eq!(differs(&source, &out), None, "{source:?} -> {out:?}");
        }
    }
    println!("{tried} inputs, {accepted} accepted");
    assert!(accepted > tried / 20);
}
