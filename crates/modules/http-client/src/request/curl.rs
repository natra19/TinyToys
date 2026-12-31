//! A pasted cURL command, and `Copy as cURL`. Nothing a command names is opened or read.

use tt_http::assemble::{self, Input};
use tt_http::curl::parse::{LeftOut, parse};
use tt_http::curl::write::{self, Options, Shell, Warning};
use tt_http::mask;
use tt_http::model::{Auth, Folder, Request, Row, SecretValue};
use tt_http::store::limits::check_request;
use tt_http::vars::Dynamic;

use super::Draft;
use super::prepare::{Scope, origin};
use crate::adapters;
use crate::collections::save::secret_fields;
use crate::trust::text;

/// The shells in the order they are offered.
pub(crate) const SHELLS: [(Shell, &str); 3] = [
    (Shell::PowerShell, "PowerShell"),
    (Shell::Cmd, "Command Prompt"),
    (Shell::Bash, "bash"),
];

/// What a pasted command became.
pub(crate) struct Imported {
    pub(crate) draft: Draft,
    /// The line shown under the URL; empty when everything was brought over.
    pub(crate) note: String,
}

fn note(left_out: &[LeftOut], insecure: bool) -> String {
    let mut lines = Vec::new();
    if insecure {
        lines.push("Certificate checking is off for this tab (-k).".to_owned());
    }
    // options, descriptions and whole sentences each get their own wording
    let (mut options, mut parts, mut sentences) = (Vec::new(), Vec::new(), Vec::new());
    for item in left_out {
        match item {
            LeftOut::Option(name) => options.push(name.clone()),
            LeftOut::File(_) | LeftOut::CmdLosesText | LeftOut::NotExpanded => {
                sentences.push(item.to_string());
            }
            LeftOut::MissingValue(_) => sentences.push(format!("{item}.")),
            _ => parts.push(lower_first(&item.to_string())),
        }
    }
    if let Some(last) = options.pop() {
        lines.push(if options.is_empty() {
            format!("{last} is not supported and was left out.")
        } else {
            let others = options.join(", ");
            format!("{others} and {last} are not supported and were left out.")
        });
    }
    if !parts.is_empty() {
        lines.push(format!("Left out: {}.", parts.join("; ")));
    }
    lines.extend(sentences);
    lines.join(" ")
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

pub(crate) fn import(text: &str, scope: &Scope) -> Result<Imported, String> {
    let parsed = parse(text).map_err(|e| e.to_string())?;
    check_request(&parsed.request).map_err(|over| format!("Not imported: {over}."))?;
    let mut draft = Draft {
        request: parsed.request,
        unsaved: true,
        ..Draft::default()
    };
    // `-k` covers this tab and the origin the command names, nothing else
    if parsed.insecure
        && let Some(origin) = origin(&draft.request, scope)
    {
        draft.local.certificate_off.insert(origin);
    }
    let insecure = !draft.local.certificate_off.is_empty();
    let note = note(&parsed.left_out, insecure);
    Ok(Imported { draft, note })
}

/// The command for one shell.
pub(crate) struct Copied {
    /// The real text, for the clipboard.
    pub(crate) text: String,
    /// The same with known secrets hidden, for the preview.
    pub(crate) shown: String,
    /// It holds a secret or has a credential header, as the clipboard must know.
    pub(crate) has_secret: bool,
    pub(crate) warnings: String,
}

fn warning(warning: &Warning) -> String {
    match warning {
        Warning::Missing(names) => {
            let names: Vec<String> = names.iter().map(|name| text::name(name)).collect();
            format!("No value for {}.", names.join(", "))
        }
        Warning::NoOAuthToken => "No OAuth token to include.".to_owned(),
        Warning::ClientCertificate => "The client certificate is not in the command.".to_owned(),
        Warning::CapturedValues => "The command holds captured values in clear.".to_owned(),
        Warning::RedirectsOff => {
            "-L is left out: curl would keep the secret on another host.".to_owned()
        }
        Warning::RelativeFile(path) => {
            format!("{} is read from the folder curl runs in.", text::path(path))
        }
    }
}

/// Shown in place of a command that can't be written without its secrets.
const NO_PREVIEW: &str = "The command holds secrets and can't be previewed.";

/// Stands for a secret while the preview is written: no shell quotes or recodes it, which the
/// mask itself would not survive.
const STAND_IN: &str = "TTHIDDEN";

/// The command as `real` gives it, made from masked values: hiding them in the finished text
/// would miss the ways a shell quotes them.
fn preview(request: &Request, scope: &Scope, real: &Input, options: &Options) -> String {
    let mut request = request.clone();
    let mut collection = scope.collection.clone();
    let mut folders = scope.folders.clone();
    stand_in_for_typed(&mut request.auth, &mut request.headers);
    if let Some(collection) = &mut collection {
        stand_in_for_typed(&mut collection.auth, &mut collection.headers);
    }
    for folder in &mut folders {
        stand_in_for_typed(&mut folder.auth, &mut folder.headers);
    }
    let folders: Vec<&Folder> = folders.iter().collect();
    let variables = scope.variables.with_stand_in(STAND_IN);
    let stored = |key: &str| scope.stored.get(key).map(|_| STAND_IN.to_owned());
    let input = Input {
        request: &request,
        collection: collection.as_ref(),
        folders: &folders,
        variables: &variables,
        stored_secret: &stored,
        ..*real
    };
    match (write::write(&input, options), assemble::assemble(&input)) {
        // the headers made of a secret, then the stand-in wherever else it went
        (Ok(curl), Ok(wire)) => wire.secrets.scrub(&curl.text).replace(STAND_IN, mask::MASK),
        _ => NO_PREVIEW.to_owned(),
    }
}

/// Credentials typed as they are, into Auth or a credential header.
fn stand_in_for_typed(auth: &mut Auth, headers: &mut [Row]) {
    let typed = |text: &str| !text.is_empty() && !text.contains("{{");
    for field in secret_fields(auth) {
        if matches!(field, SecretValue::Template(text) if typed(text)) {
            *field = SecretValue::Template(STAND_IN.to_owned());
        }
    }
    for row in headers {
        if mask::is_credential_header(&row.name) && typed(&row.value) {
            STAND_IN.clone_into(&mut row.value);
        }
    }
}

pub(crate) fn command(
    draft: &Draft,
    scope: &Scope,
    shell: Shell,
    include_secrets: bool,
    follow_redirects: bool,
    // the stored OAuth token of these settings; never fetched for a command
    token: Option<&str>,
) -> Result<Copied, String> {
    let dynamic = Dynamic::new(adapters::now_ms(), adapters::random());
    let boundary = adapters::boundary();
    let stored = |key: &str| scope.stored.get(key).cloned();
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    let cookies = |_: &tt_http::assemble::Url| None;
    let input = Input {
        request: &draft.request,
        collection: scope.collection.as_ref(),
        folders: &folders,
        variables: &scope.variables,
        dynamic: &dynamic,
        stored_secret: &stored,
        cookies: &cookies,
        user_agent: tt_http::assemble::USER_AGENT,
        boundary: &boundary,
    };
    let insecure = origin(&draft.request, scope)
        .is_some_and(|origin| draft.local.certificate_off.contains(&origin));
    let options = Options {
        shell,
        include_secrets,
        follow_redirects,
        insecure,
        oauth_token: token.filter(|_| include_secrets),
    };
    let curl = write::write(&input, &options).map_err(|e| e.to_string())?;
    let shown = if include_secrets {
        let token = token.map(|_| STAND_IN);
        preview(
            &draft.request,
            scope,
            &input,
            &Options {
                oauth_token: token,
                ..options
            },
        )
    } else {
        curl.text.clone()
    };
    // by name: its value may come from a variable that is not marked secret
    let credential = assemble::assemble(&input).is_ok_and(|wire| {
        wire.headers
            .iter()
            .any(|header| mask::is_credential_header(header.name.expose()))
    });
    Ok(Copied {
        has_secret: curl.has_secret || credential,
        text: curl.text,
        shown,
        warnings: curl
            .warnings
            .iter()
            .map(warning)
            .collect::<Vec<_>>()
            .join(" "),
    })
}
