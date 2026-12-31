//! Exporting to other tools' files. cURL is in [`crate::curl`].
//!
//! Both exports are pure: they give the files and the list of what will be left out, so the
//! list can be shown before anything is written. Secret values are written only on request.

mod budget;
pub mod http_file;
mod merge;
pub mod postman;
mod source;

use std::collections::HashSet;

use crate::import::finish::clean;
use crate::import::finish::secrets::move_out;
use crate::import::report::cell;
use crate::import::{Bundle, Item, Secret};
use crate::model::{Auth, CaptureSource, HttpVersion, Request, SecretValue};

use budget::Budget;

pub use crate::import::LeftOut;
pub use budget::{ExportError, MAX_OUTPUT};
pub use source::from_tree;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// Off every time.
    pub include_secrets: bool,
    /// Names of requests with settings kept on this PC (certificate off, proxy).
    pub local_settings: &'a [String],
}

#[derive(Clone, PartialEq, Eq)]
pub struct ExportFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct Export {
    /// The first is the one the save dialog names; the others go beside it.
    pub files: Vec<ExportFile>,
    pub left_out: Vec<LeftOut>,
    /// A secret value is in the files.
    pub has_secret: bool,
}

/// Never prints the files, which may hold secrets.
impl std::fmt::Debug for Export {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Export")
            .field("files", &self.files.len())
            .field("has_secret", &self.has_secret)
            .finish_non_exhaustive()
    }
}

/// What the plain `export` calls answer when nothing could be built: no file and the reason.
fn refused(error: ExportError) -> Export {
    Export {
        files: Vec::new(),
        left_out: vec![LeftOut {
            at: String::new(),
            what: error.to_string(),
        }],
        has_secret: false,
    }
}

struct Notes<'a> {
    options: Options<'a>,
    budget: Budget<'a>,
    left_out: Vec<LeftOut>,
    has_secret: bool,
}

impl Notes<'_> {
    fn add(&mut self, at: &str, what: &str) {
        let entry = LeftOut {
            at: at.to_owned(),
            what: what.to_owned(),
        };
        if self.left_out.len() < 1_000 && !self.left_out.contains(&entry) {
            self.left_out.push(entry);
        }
    }

    /// A secret field as it is written: its value, or a reference of the field's name.
    fn field(&mut self, value: &mut SecretValue, name: &str, secrets: &[Secret], at: &str) {
        let reference = || SecretValue::Template(format!("{{{{{name}}}}}"));
        let SecretValue::Stored(key) = value else {
            return;
        };
        let found = secrets.iter().find(|s| s.name == *key);
        *value = match found {
            Some(secret) if self.options.include_secrets => {
                self.has_secret = true;
                SecretValue::Template(secret.value.clone())
            }
            Some(_) => reference(),
            None => {
                if self.options.include_secrets {
                    self.add(at, "a secret with no value on this PC");
                }
                reference()
            }
        };
    }

    fn auth(&mut self, auth: &mut Auth, secrets: &[Secret], at: &str) {
        match auth {
            Auth::Inherit | Auth::None => {}
            Auth::ClientCert => self.add(at, "the client certificate"),
            Auth::Basic { password, .. } | Auth::Digest { password, .. } => {
                self.field(password, "password", secrets, at);
            }
            Auth::Bearer { token } => self.field(token, "token", secrets, at),
            Auth::ApiKey { value, .. } => self.field(value, "apiKey", secrets, at),
            Auth::OAuth2(oauth) => {
                self.field(&mut oauth.client_secret, "clientSecret", secrets, at);
            }
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                ..
            } => {
                self.field(access_key, "accessKey", secrets, at);
                self.field(secret_key, "secretKey", secrets, at);
                self.field(session_token, "sessionToken", secrets, at);
            }
        }
    }

    fn request(&mut self, request: &mut Request, secrets: &[Secret], at: &str) {
        self.auth(&mut request.auth, secrets, at);
        if !request.captures.is_empty() {
            let script_like = request
                .captures
                .iter()
                .any(|c| c.from != CaptureSource::Status);
            let what = if script_like {
                "captures"
            } else {
                "the capture of the status"
            };
            self.add(at, what);
        }
        if request.settings.timeout_ms.is_some() {
            self.add(at, "the timeout");
        }
        if request.settings.http_version != HttpVersion::Automatic {
            self.add(at, "the HTTP version");
        }
        if !request.skip_headers.is_empty() {
            self.add(at, "unchecked inherited headers");
        }
    }

    fn items(&mut self, items: &mut [Item], secrets: &[Secret], at: &str) {
        for item in items {
            match item {
                Item::Request(request) => {
                    let here = format!("{at}{}", request.name);
                    self.request(request, secrets, &here);
                }
                Item::Folder(folder) => {
                    let here = format!("{at}{}/", folder.folder.name);
                    self.auth(&mut folder.folder.auth, secrets, &here);
                    self.items(&mut folder.items, secrets, &here);
                }
            }
        }
    }
}

/// Environments of one name would become one set of variables: the later ones get a number.
fn unique_environments(bundle: &mut Bundle, notes: &mut Notes) {
    let mut taken = HashSet::new();
    for item in &mut bundle.environments {
        let name = item.environment.name.clone();
        let mut unique = name.clone();
        let mut number = 1;
        while !taken.insert(unique.clone()) {
            number += 1;
            unique = format!("{name}-{number}");
        }
        if unique != name {
            let what = format!("another environment has this name: it is written as {unique}");
            notes.add(&name, &what);
            item.environment.name = unique;
        }
    }
}

/// A name made from a URL can hold its credential.
fn screen_names(bundle: &mut Bundle, notes: &mut Notes) {
    fn screen(name: &mut String, notes: &mut Notes) {
        let screened = cell(name);
        if screened != *name && !name.chars().any(char::is_control) {
            notes.add(&screened, "parts of a name that could hold a credential");
            *name = screened;
        }
    }
    fn items(list: &mut [Item], notes: &mut Notes) {
        for item in list {
            match item {
                Item::Request(request) => screen(&mut request.name, notes),
                Item::Folder(folder) => {
                    screen(&mut folder.folder.name, notes);
                    items(&mut folder.items, notes);
                }
            }
        }
    }
    screen(&mut bundle.collection.name, notes);
    for item in &mut bundle.environments {
        screen(&mut item.environment.name, notes);
    }
    items(&mut bundle.items, notes);
}

/// The bundle as an export may write it: nothing that would say more than it is, no `Stored`
/// references and, without secrets, no literal credential anywhere the import would have moved
/// one from.
fn prepare<'a>(
    bundle: &Bundle,
    options: Options<'a>,
    cancelled: &'a dyn Fn() -> bool,
) -> Result<(Bundle, Notes<'a>), ExportError> {
    let budget = Budget::new(cancelled);
    budget.wanted()?;
    let mut copy = bundle.clone();
    let mut notes = Notes {
        options,
        budget,
        left_out: Vec::new(),
        has_secret: false,
    };
    clean(&mut copy);
    if options.include_secrets {
        let folders = copy
            .requests()
            .iter()
            .flat_map(|r| r.0.clone())
            .any(|f| !f.secrets.is_empty());
        notes.has_secret = folders
            || !copy.secrets.is_empty()
            || copy.environments.iter().any(|e| !e.secrets.is_empty());
    } else {
        move_out(&mut copy, [0; 16]);
        screen_names(&mut copy, &mut notes);
        notes.add("", "secret values");
    }
    // Files that could not be read, and what was refused above.
    notes.left_out.extend(copy.report.left_out.iter().cloned());
    unique_environments(&mut copy, &mut notes);
    for name in options.local_settings {
        notes.add(&cell(name), "settings kept on this PC (certificate, proxy)");
    }
    let secrets = copy.auth_secrets.clone();
    let name = copy.collection.name.clone();
    notes.auth(&mut copy.collection.auth, &secrets, &name);
    notes.items(&mut copy.items, &secrets, "");
    notes.budget.wanted()?;
    Ok((copy, notes))
}
