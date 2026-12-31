//! Splitting a command into its arguments as bash or cmd would, without expanding anything.

use std::iter::Peekable;
use std::str::Chars;

use super::{ParseError, Shell};

pub(super) struct Split {
    pub words: Vec<String>,
    pub shell: Shell,
    pub rest_ignored: bool,
    pub not_expanded: bool,
    /// The `^"…^"` form that browsers write.
    pub caret_quotes: bool,
}

/// Drops white space and a copied prompt sign before the command.
pub(super) fn strip_prompt(text: &str) -> &str {
    let text = text.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    text.strip_prefix("$ ")
        .or_else(|| text.strip_prefix("> "))
        .map_or(text, str::trim_start)
}

/// PowerShell that is not the form this app writes: reading it as bash would be a guess.
pub(super) fn is_other_powershell(text: &str) -> bool {
    let text = strip_prompt(text);
    let lower = text.to_ascii_lowercase();
    let cmdlet = ["invoke-webrequest", "invoke-restmethod", "$session"]
        .iter()
        .any(|start| lower.starts_with(start));
    let curl = lower.starts_with("curl");
    let continued = curl && text.lines().any(|line| line.ends_with(" `"));
    cmdlet || continued
}

pub(super) fn split(text: &str) -> Result<Split, ParseError> {
    if text.starts_with("& {") {
        return powershell(text);
    }
    if let Some(input) = text.strip_prefix(HEREDOC_START) {
        let (config, after) = input
            .split_once(HEREDOC_END)
            .ok_or(ParseError::Unterminated)?;
        return config_words(config, Shell::Bash, !after.trim().is_empty());
    }
    match shell_of(text) {
        Shell::PowerShell => Err(ParseError::PowerShell),
        Shell::Bash => bash(text),
        Shell::Cmd => cmd(text),
    }
}

/// The first `'` means bash and the first `^` means cmd; `"` belongs to both.
fn shell_of(text: &str) -> Shell {
    let mut chars = text.chars();
    let mut double = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => double = !double,
            '\'' if !double => return Shell::Bash,
            '^' if !double => return Shell::Cmd,
            _ => {}
        }
    }
    if text.lines().any(|line| line.ends_with(" ^")) {
        Shell::Cmd
    } else {
        Shell::Bash
    }
}

#[derive(Default)]
struct Words {
    done: Vec<String>,
    current: Vec<u8>,
    open: bool,
}

impl Words {
    fn push(&mut self, c: char) {
        self.open = true;
        self.current
            .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }

    fn end(&mut self) {
        if std::mem::take(&mut self.open) {
            let bytes = std::mem::take(&mut self.current);
            self.done.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
}

fn bash(text: &str) -> Result<Split, ParseError> {
    let mut chars = text.chars().peekable();
    let mut words = Words::default();
    let mut not_expanded = false;
    let mut rest_ignored = false;
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.end(),
            '\\' => match chars.next() {
                Some('\n') | None => {}
                Some(next) => words.push(next),
            },
            '\'' => single_quoted(&mut chars, &mut words)?,
            '"' => not_expanded |= double_quoted(&mut chars, &mut words)?,
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                ansi_quoted(&mut chars, &mut words)?;
            }
            '\n' | ';' | '&' | '|' | '<' | '>' => {
                rest_ignored = chars.any(|c| !c.is_whitespace() && c != ';');
                break;
            }
            '#' if !words.open => {
                chars.find(|&c| c == '\n');
                rest_ignored = chars.any(|c| !c.is_whitespace());
                break;
            }
            '$' | '`' => {
                not_expanded = true;
                words.push(c);
            }
            other => words.push(other),
        }
    }
    words.end();
    Ok(Split {
        words: words.done,
        shell: Shell::Bash,
        rest_ignored,
        not_expanded,
        caret_quotes: false,
    })
}

fn single_quoted(chars: &mut Peekable<Chars>, words: &mut Words) -> Result<(), ParseError> {
    words.open = true;
    for c in chars.by_ref() {
        if c == '\'' {
            return Ok(());
        }
        words.push(c);
    }
    Err(ParseError::Unterminated)
}

/// Returns whether bash would have expanded something.
fn double_quoted(chars: &mut Peekable<Chars>, words: &mut Words) -> Result<bool, ParseError> {
    words.open = true;
    let mut expands = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => return Ok(expands),
            '\\' => match chars.next() {
                Some(next @ ('$' | '`' | '"' | '\\')) => words.push(next),
                Some('\n') => {}
                Some(next) => {
                    words.push('\\');
                    words.push(next);
                }
                None => break,
            },
            other => {
                expands |= matches!(other, '$' | '`');
                words.push(other);
            }
        }
    }
    Err(ParseError::Unterminated)
}

/// `$'…'`
fn ansi_quoted(chars: &mut Peekable<Chars>, words: &mut Words) -> Result<(), ParseError> {
    words.open = true;
    while let Some(c) = chars.next() {
        match c {
            '\'' => return Ok(()),
            '\\' => escape(chars, words)?,
            other => words.push(other),
        }
    }
    Err(ParseError::Unterminated)
}

fn escape(chars: &mut Peekable<Chars>, words: &mut Words) -> Result<(), ParseError> {
    let c = chars.next().ok_or(ParseError::Unterminated)?;
    let simple = match c {
        'a' => '\u{7}',
        'b' => '\u{8}',
        'e' | 'E' => '\u{1b}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\u{b}',
        '\\' | '\'' | '"' | '?' => c,
        '0'..='7' => {
            let first = c.to_digit(8).unwrap_or(0);
            let value = digits(chars, 8, 2, first).0;
            // bash keeps the low byte of `\777`.
            words.current.push(value as u8);
            return Ok(());
        }
        'x' => {
            match digits(chars, 16, 2, 0) {
                (value, 1..) => words.current.push(value as u8),
                _ => "\\x".chars().for_each(|c| words.push(c)),
            }
            return Ok(());
        }
        'u' | 'U' => {
            unicode(chars, words, c);
            return Ok(());
        }
        'c' => {
            let next = chars.next().ok_or(ParseError::Unterminated)?;
            words.current.push((u32::from(next) & 0x1f) as u8);
            return Ok(());
        }
        other => {
            words.push('\\');
            other
        }
    };
    words.push(simple);
    Ok(())
}

/// Reads up to `most` further digits; returns the value and how many were read.
fn digits(chars: &mut Peekable<Chars>, radix: u32, most: usize, mut value: u32) -> (u32, usize) {
    let mut read = 0;
    while read < most {
        let Some(digit) = chars.peek().and_then(|c| c.to_digit(radix)) else {
            break;
        };
        chars.next();
        value = value.wrapping_mul(radix).wrapping_add(digit);
        read += 1;
    }
    (value, read)
}

/// `\uXXXX` and `\UXXXXXXXX`; two escapes of a surrogate pair are one character.
fn unicode(chars: &mut Peekable<Chars>, words: &mut Words, kind: char) {
    let most = if kind == 'u' { 4 } else { 8 };
    let (mut value, read) = digits(chars, 16, most, 0);
    if read == 0 {
        words.push('\\');
        words.push(kind);
        return;
    }
    if (0xd800..0xdc00).contains(&value) {
        let mut ahead = chars.clone();
        if ahead.next() == Some('\\') && ahead.next() == Some('u') {
            let (low, _) = digits(&mut ahead, 16, 4, 0);
            if (0xdc00..0xe000).contains(&low) {
                value = 0x10000 + ((value - 0xd800) << 10) + (low - 0xdc00);
                *chars = ahead;
            }
        }
    }
    words.push(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER));
}

fn cmd(text: &str) -> Result<Split, ParseError> {
    let (line, rest_ignored) = cmd_line(text);
    Ok(Split {
        words: c_arguments(&line),
        shell: Shell::Cmd,
        rest_ignored,
        not_expanded: false,
        caret_quotes: text.contains("^\""),
    })
}

/// What `cmd.exe` hands to the program: carets removed, up to the end of the command.
fn cmd_line(text: &str) -> (String, bool) {
    let mut chars = text.chars();
    let mut line = String::new();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '^' if !quoted => match chars.next() {
                // The line goes on; the first character of the next one is taken as it is.
                Some('\n') => line.extend(chars.next()),
                Some(next) => line.push(next),
                None => {}
            },
            '"' => {
                quoted = !quoted;
                line.push(c);
            }
            '&' | '|' | '<' | '>' if !quoted => return (line, true),
            '\n' => return (line, chars.any(|c| !c.is_whitespace())),
            other => line.push(other),
        }
    }
    (line, false)
}

/// The argument rules of the Microsoft C runtime.
fn c_arguments(line: &str) -> Vec<String> {
    let mut chars = line.chars().peekable();
    let mut words = Words::default();
    let mut quoted = false;
    let mut slashes = 0;
    while let Some(c) = chars.next() {
        if c == '\\' {
            slashes += 1;
            words.open = true;
            continue;
        }
        let literal_quote = c == '"' && slashes % 2 == 1;
        let kept = if c == '"' { slashes / 2 } else { slashes };
        (0..kept).for_each(|_| words.push('\\'));
        slashes = 0;
        match c {
            '"' if literal_quote => words.push('"'),
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                words.push('"');
            }
            '"' => {
                quoted = !quoted;
                words.open = true;
            }
            ' ' | '\t' | '\n' if !quoted => words.end(),
            other => words.push(other),
        }
    }
    (0..slashes).for_each(|_| words.push('\\'));
    words.end();
    words.done
}

const HEREDOC_START: &str = "curl --config - <<'EOF'\n";
const HEREDOC_END: &str = "\nEOF";

/// The PowerShell form this app writes: a curl config file in a `@'…'@` string.
fn powershell(text: &str) -> Result<Split, ParseError> {
    let (_, rest) = text.split_once("@'\n").ok_or(ParseError::PowerShell)?;
    let (config, after) = rest.split_once("\n'@").ok_or(ParseError::Unterminated)?;
    let after = after.trim();
    if !after.starts_with("| curl.exe --config -") {
        return Err(ParseError::PowerShell);
    }
    config_words(config, Shell::PowerShell, !after.ends_with('}'))
}

/// The lines of a config file as long options.
fn config_words(config: &str, shell: Shell, rest_ignored: bool) -> Result<Split, ParseError> {
    let mut words = vec!["curl".to_owned()];
    for line in config.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once(" = ") {
            Some((name, value)) => {
                words.push(format!("--{name}"));
                words.push(config_value(value).ok_or(ParseError::Unterminated)?);
            }
            None => words.push(format!("--{line}")),
        }
    }
    Ok(Split {
        words,
        shell,
        rest_ignored,
        not_expanded: false,
        caret_quotes: false,
    })
}

/// `"…"` with the escapes of a curl config file.
fn config_value(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'v' => '\u{b}',
                other => other,
            },
            other => other,
        });
    }
    Some(out)
}
