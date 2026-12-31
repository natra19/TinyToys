//! One argument for one shell. Every value of a command goes through here.

use std::fmt::Write as _;

use thiserror::Error;

use super::Shell;

/// Why a text cannot be an argument of a shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum QuoteError {
    #[error("no command can hold a NUL character.")]
    Nul,
    #[error("Command Prompt would change non-English text. Copy as PowerShell instead.")]
    NonAscii,
    #[error("Command Prompt can't carry tabs or control characters. Copy as PowerShell instead.")]
    Control,
    #[error("Command Prompt may treat ! as a variable. Copy as PowerShell instead.")]
    Exclamation,
    #[error("This command can't carry some control characters.")]
    Unescapable,
    #[error("Characters that change the reading direction would disguise the command.")]
    Direction,
}

/// The `Bidi_Control` characters of Unicode: they reorder what is shown, not what runs.
fn changes_direction(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// A value of a curl config file, for the forms that give curl the options on its input.
pub(super) fn quote_config(text: &str) -> Result<String, QuoteError> {
    if text.contains('\0') {
        return Err(QuoteError::Nul);
    }
    config(text)
}

pub(super) fn quote(text: &str, shell: Shell) -> Result<String, QuoteError> {
    if text.contains('\0') {
        return Err(QuoteError::Nul);
    }
    match shell {
        Shell::Bash => Ok(bash(text)),
        Shell::Cmd => cmd(text),
        Shell::PowerShell => config(text),
    }
}

/// `'…'`, in which bash treats nothing specially; a `'` ends it, adds `\'` and starts again.
/// A control character (a newline, a tab, an escape sequence) would be acted on by the terminal
/// or by completion and history expansion, so such text is written as `$'…'` on one line.
fn bash(text: &str) -> String {
    let hidden = |c: char| c.is_control() || changes_direction(c);
    if !text.chars().any(hidden) {
        return format!("'{}'", text.replace('\'', r"'\''"));
    }
    let mut out = String::from("$'");
    for c in text.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '\'' => out.push_str(r"\'"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '!' => out.push_str(r"\x21"),
            c if hidden(c) => {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    let _ = write!(out, r"\x{byte:02x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Two layers. For the C runtime of curl the argument is `"…"` with `\` before each `"` and the
/// backslashes before a `"` doubled. For cmd every character it acts on, `"` included, gets a
/// `^`, so cmd never enters its own quoted state, in which `^` would not work.
///
/// - `% `: cmd replaces `%NAME%` before it reads carets. A `^` also goes before the character
///   after each `%`, so any name between two of them starts with `^` and matches no variable.
/// - newline: `^`, newline, empty line.
/// - `!`: refused; with delayed expansion it can even end the quoting of curl.
/// - non-ASCII: refused; curl gets the ANSI code page, which turns some characters into `"`.
/// - other controls, tab and CR included: refused; cmd drops them or completes file names.
fn cmd(text: &str) -> Result<String, QuoteError> {
    if !text.is_ascii() {
        return Err(QuoteError::NonAscii);
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(QuoteError::Control);
    }
    if text.contains('!') {
        return Err(QuoteError::Exclamation);
    }
    let mut out = String::from("^\"");
    let mut after_percent = false;
    for c in c_runtime(text).chars() {
        match c {
            '\n' => out.push_str("^\n\n"),
            '(' | ')' | '%' | '^' | '"' | '<' | '>' | '&' | '|' => {
                out.push('^');
                out.push(c);
            }
            c => {
                if after_percent {
                    out.push('^');
                }
                out.push(c);
            }
        }
        after_percent = c == '%';
    }
    out.push_str("^\"");
    Ok(out)
}

/// A quoted value of a curl config file, which reaches curl from a `@'…'@` string of PowerShell
/// or a `<<'EOF'` here-document of bash. Neither reads anything in it. PowerShell reads nothing in such a string; only a line that starts with a quote and `@` ends
/// it, and each line of the config starts with an option name. curl knows the escapes
/// `\\ \" \n \r \t \v`; other control characters, and the Unicode line separators, would
/// stand raw in the pasted text and are refused.
fn config(text: &str) -> Result<String, QuoteError> {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\u{b}' => out.push_str(r"\v"),
            // curl has no escape that gives these back.
            c if changes_direction(c) => return Err(QuoteError::Direction),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                return Err(QuoteError::Unescapable);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

/// The inside of a quoted argument of the Microsoft C runtime.
fn c_runtime(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut slashes = 0;
    for c in text.chars() {
        if c == '"' {
            (0..=slashes).for_each(|_| out.push('\\'));
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
        out.push(c);
    }
    // Before the closing quote.
    (0..slashes).for_each(|_| out.push('\\'));
    out
}
