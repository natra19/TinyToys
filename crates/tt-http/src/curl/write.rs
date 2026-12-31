//! A request becomes a curl command. It is assembled as for Send, then each part is quoted for
//! the shell; a part that cannot be expressed exactly is refused.

mod command;
mod hide;
mod quote;
mod text;

use thiserror::Error;

use crate::assemble::{AssembleError, Input, assemble, effective_auth};
use crate::model::{Auth, HttpVersion};

pub use super::Shell;
pub use quote::QuoteError;

/// The choices of `Copy as cURL`.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    pub shell: Shell,
    /// Off by default: secrets stay as `{{names}}`.
    pub include_secrets: bool,
    /// The effective setting of the request.
    pub follow_redirects: bool,
    /// Certificate checking is off for this request on this PC: `-k`.
    pub insecure: bool,
    /// A current OAuth 2 access token; used only with secrets.
    pub oauth_token: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Warning {
    /// Variables with no value stay as `{{name}}`.
    Missing(Vec<String>),
    NoOAuthToken,
    ClientCertificate,
    /// Captured values are written as they are.
    CapturedValues,
    /// `-L` is left out: curl could take a secret to another host.
    RedirectsOff,
    /// A file path that curl reads from the folder the command runs in.
    RelativeFile(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WriteError {
    #[error(transparent)]
    Assemble(#[from] AssembleError),
    /// `part` names where, never what.
    #[error("The {part} can't be written: {reason}")]
    Quote {
        part: &'static str,
        reason: QuoteError,
    },
    #[error("curl can't express the {0}.")]
    Curl(&'static str),
    #[error("The command is longer than Command Prompt accepts. Copy as PowerShell instead.")]
    TooLong,
}

/// The command and what the user is to be told about it.
#[derive(Clone)]
pub struct Curl {
    pub text: String,
    /// The command holds a secret: write it to the clipboard with the exclusion formats.
    pub has_secret: bool,
    pub warnings: Vec<Warning>,
}

/// Never prints the command, which may hold secrets.
impl std::fmt::Debug for Curl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Curl")
            .field("has_secret", &self.has_secret)
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

pub fn write(input: &Input, options: &Options) -> Result<Curl, WriteError> {
    if options.include_secrets {
        let wire = assemble(input)?;
        return command::render(input, &wire, options);
    }
    let (auth, _) = effective_auth(input.request, input.folders, input.collection);
    let api_key = match auth {
        Auth::ApiKey {
            name, placement, ..
        } => Some((name.as_str(), *placement)),
        _ => None,
    };
    let request = hide::request(input.request, api_key);
    let variables = input.variables.without_secrets();
    let stored = |_: &str| Some(hide::PLACEHOLDER.to_owned());
    let cookies =
        |url: &crate::assemble::Url| (input.cookies)(url).map(|_| "{{cookies}}".to_owned());
    let safe = Input {
        request: &request,
        collection: input.collection,
        folders: input.folders,
        variables: &variables,
        dynamic: input.dynamic,
        stored_secret: &stored,
        cookies: &cookies,
        user_agent: input.user_agent,
        boundary: input.boundary,
    };
    let wire = assemble(&safe)?;
    command::render(&safe, &wire, options)
}

fn http11(input: &Input) -> bool {
    input.request.settings.http_version == HttpVersion::Http11
}

#[cfg(test)]
mod tests;
