//! The options as the text of one shell's command.

use super::quote::{QuoteError, quote, quote_config};
use super::{Shell, WriteError};

/// The longest command line of cmd.
const CMD_LIMIT: usize = 8191;

/// An option, and its value with the name of the part it comes from. The URL has no option.
pub(super) type Argument = (&'static str, Option<(String, &'static str)>);

/// Without `$OutputEncoding`, 5.1 sends `?` for all that is not ASCII. A console set to UTF-8
/// makes 5.1 put a byte order mark before the text, which curl refuses, so the input encoding is
/// set to one without it and put back.
const PS_START: &str = "& { $OutputEncoding = [Text.UTF8Encoding]::new($false); \
     $e = [Console]::InputEncoding; [Console]::InputEncoding = $OutputEncoding; try { @'\n";
const PS_END: &str = "\n'@ | curl.exe --config - } finally { [Console]::InputEncoding = $e } }";
const HEREDOC_START: &str = "curl --config - <<'EOF'\n";
const HEREDOC_END: &str = "\nEOF";

/// Git Bash on Windows hands arguments to curl in the ANSI code page, which can turn a
/// character into a quote and split the argument, and it rewrites what looks like a path. The
/// input of curl is passed on untouched.
fn needs_input(arguments: &[Argument]) -> bool {
    arguments
        .iter()
        .filter_map(|(_, value)| value.as_ref())
        .any(|(value, _)| {
            !value.is_ascii()
                || value.starts_with('/')
                || value.contains("=/")
                || value.contains("@/")
        })
}

/// The name of an option in a config file.
fn config_name(flag: &str) -> &str {
    match flag {
        "" => "url",
        "-X" => "request",
        "-H" => "header",
        "-u" => "user",
        "-F" => "form",
        "-g" => "globoff",
        "-k" => "insecure",
        "-L" => "location",
        long => long.trim_start_matches('-'),
    }
}

/// One option a line. Each line starts with a name, so none can end the string around them.
fn config_file(arguments: &[Argument]) -> Result<String, WriteError> {
    let lines: Result<Vec<String>, WriteError> = arguments
        .iter()
        .map(|(flag, value)| match value {
            Some((value, part)) => {
                let value = quoted(quote_config(value), part)?;
                Ok(format!("{} = {value}", config_name(flag)))
            }
            None => Ok(config_name(flag).to_owned()),
        })
        .collect();
    Ok(lines?.join("\n"))
}

fn words(arguments: &[Argument], shell: Shell, next: &str) -> Result<String, WriteError> {
    let words: Result<Vec<String>, WriteError> = arguments
        .iter()
        .map(|(flag, value)| match value {
            Some((value, part)) => {
                let value = quoted(quote(value, shell), part)?;
                Ok(if flag.is_empty() {
                    value
                } else {
                    format!("{flag} {value}")
                })
            }
            None => Ok((*flag).to_owned()),
        })
        .collect();
    Ok(format!("curl {}", words?.join(next)))
}

fn quoted(value: Result<String, QuoteError>, part: &'static str) -> Result<String, WriteError> {
    value.map_err(|reason| WriteError::Quote { part, reason })
}

pub(super) fn text(arguments: &[Argument], shell: Shell) -> Result<String, WriteError> {
    let text = match shell {
        Shell::Bash if needs_input(arguments) => {
            format!("{HEREDOC_START}{}{HEREDOC_END}", config_file(arguments)?)
        }
        Shell::Bash => words(arguments, Shell::Bash, " \\\n  ")?,
        Shell::Cmd => words(arguments, Shell::Cmd, " ^\n  ")?,
        Shell::PowerShell => format!("{PS_START}{}{PS_END}", config_file(arguments)?),
    };
    if shell == Shell::Cmd && text.len() > CMD_LIMIT {
        return Err(WriteError::TooLong);
    }
    Ok(text)
}
