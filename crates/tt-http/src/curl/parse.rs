//! A pasted curl command becomes a request and a list of what was not brought over.

mod auth;
mod body;
mod options;
mod words;

use std::fmt;

use thiserror::Error;

use crate::model::Request;

pub use super::Shell;

/// Longest command that is read.
const MAX_COMMAND: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("This is not a cURL command.")]
    NotCurl,
    #[error("This PowerShell command is not supported. Copy the request as cURL for bash.")]
    PowerShell,
    #[error("The command has no URL.")]
    NoUrl,
    #[error("A quote is not closed.")]
    Unterminated,
    #[error("The command is too long.")]
    TooLong,
}

/// Something of the command that the request does not hold. No variant carries a value of a
/// header, of data or of a credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// A flag this reader does not bring over, as written without its value.
    Option(String),
    /// The word after an unknown option, taken to be its value.
    UnknownValue,
    ExtraUrls(usize),
    /// A file named by `@` that only the user may choose to read; the name as written.
    File(String),
    /// Text behind the command: another command, a pipe or a redirection.
    Rest,
    /// `$VAR`, `$(…)` or a backtick that the shell would have filled in: kept as written.
    NotExpanded,
    /// A cmd command from a browser: non-ASCII text may have become spaces.
    CmdLosesText,
    /// An option without its value.
    MissingValue(String),
    /// Something that cannot be held, described.
    Other(&'static str),
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Option(name) => write!(f, "{name}"),
            Self::UnknownValue => f.write_str("The value after an unknown option"),
            Self::ExtraUrls(1) => f.write_str("1 more URL"),
            Self::ExtraUrls(n) => write!(f, "{n} more URLs"),
            Self::File(name) => write!(f, "{name} is not read until you choose it."),
            Self::Rest => f.write_str("The text after the command"),
            Self::NotExpanded => f.write_str("Shell variables and commands are kept as written."),
            Self::CmdLosesText => {
                f.write_str("Windows cmd copies lose non-English text. Copy as bash instead.")
            }
            Self::MissingValue(name) => write!(f, "{name} has no value"),
            Self::Other(text) => f.write_str(text),
        }
    }
}

/// What a command became. The request has no name; file paths in it are as written and fall
/// under the file trust rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub request: Request,
    /// `-k`: certificate checking is to be off for the tab, and the user is told.
    pub insecure: bool,
    pub shell: Shell,
    pub left_out: Vec<LeftOut>,
}

/// Whether pasted text is meant as a curl command.
pub fn looks_like_curl(text: &str) -> bool {
    let text = words::strip_prompt(text);
    if text.starts_with("& {") {
        return text.contains("curl.exe --config -");
    }
    let first = text.split_whitespace().next().unwrap_or("");
    let first = first.trim_end_matches('^');
    first.eq_ignore_ascii_case("curl") || first.eq_ignore_ascii_case("curl.exe")
}

pub fn parse(text: &str) -> Result<Parsed, ParseError> {
    if text.len() > MAX_COMMAND {
        return Err(ParseError::TooLong);
    }
    if !looks_like_curl(text) && !words::is_other_powershell(text) {
        return Err(ParseError::NotCurl);
    }
    let text = text.replace("\r\n", "\n");
    if words::is_other_powershell(&text) {
        return Err(ParseError::PowerShell);
    }
    let split = words::split(words::strip_prompt(&text))?;
    let mut left_out = Vec::new();
    if split.rest_ignored {
        left_out.push(LeftOut::Rest);
    }
    if split.not_expanded {
        left_out.push(LeftOut::NotExpanded);
    }
    let arguments = split.words.get(1..).unwrap_or_default();
    let command = options::read(arguments, &mut left_out);
    let insecure = command.insecure;
    let request = body::build(command, &mut left_out)?;
    if split.caret_quotes && request.body != crate::model::Body::None {
        left_out.push(LeftOut::CmdLosesText);
    }
    left_out.dedup();
    Ok(Parsed {
        request,
        insecure,
        shell: split.shell,
        left_out,
    })
}

#[cfg(test)]
mod tests;
