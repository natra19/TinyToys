//! One `.http` file for all requests, and `http-client.env.json` for the environments.

mod body;

use std::collections::HashSet;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use super::MAX_OUTPUT;
use super::budget::{request_bytes, row_bytes};
use super::merge::{self, Inherited};
use super::{Export, ExportError, ExportFile, Notes, Options, prepare, refused};
use crate::assemble::{effective_auth, is_header_name};
use crate::import::http_file::any_method;
use crate::import::{Bundle, FolderItem, Item, Secret};
use crate::model::{Auth, Folder, HttpVersion, Request, Row, SecretValue, Variable, VariableValue};
use crate::store::names::slug;
use crate::vars;

/// Whether a character would end the line in an editor.
fn breaks_line(c: char) -> bool {
    c.is_control() && c != '\t' || matches!(c, '\u{2028}' | '\u{2029}')
}

/// One line: a line break would start a header or a request.
fn line(text: &str) -> String {
    text.chars().filter(|&c| !breaks_line(c)).collect()
}

/// One line that reads back as it is, else it is reported.
fn exact(text: &str, at: &str, what: &str, notes: &mut Notes) -> String {
    let written = line(text);
    if written != text || written.trim() != written {
        notes.add(at, what);
    }
    written
}

pub fn export(bundle: &Bundle, options: Options<'_>) -> Export {
    try_export(bundle, options, &|| false).unwrap_or_else(refused)
}

/// As [`export`], with the reason when nothing is built. `cancelled` is asked throughout.
pub fn try_export<'a>(
    bundle: &Bundle,
    options: Options<'a>,
    cancelled: &'a dyn Fn() -> bool,
) -> Result<Export, ExportError> {
    let (copy, mut notes) = prepare(bundle, options, cancelled)?;
    let mut out = String::new();
    variables(&mut out, &copy, &mut notes)?;
    let above: Inherited = Vec::new().into();
    let inherited = merge::level(&above, &copy.collection.headers);
    let mut walk = Walk {
        bundle: &copy,
        folders: Vec::new(),
        out,
        notes,
    };
    walk.items(&copy.items, &inherited)?;
    let Walk { out, mut notes, .. } = walk;
    let stem = slug(&copy.collection.name, "collection");
    let mut files = vec![ExportFile {
        name: format!("{stem}.http"),
        bytes: out.into_bytes(),
    }];
    files.extend(environment_files(&copy, &mut notes)?);
    Ok(Export {
        files,
        left_out: notes.left_out,
        has_secret: notes.has_secret,
    })
}

/// The requests in the order of the tree, each folder looked at once.
struct Walk<'a, 'n> {
    bundle: &'a Bundle,
    /// The folders around the current item, outermost first.
    folders: Vec<&'a Folder>,
    out: String,
    notes: Notes<'n>,
}

impl<'a> Walk<'a, '_> {
    fn items(&mut self, items: &'a [Item], inherited: &Inherited<'a>) -> Result<(), ExportError> {
        for item in items {
            match item {
                Item::Request(request) => self.request(request, inherited)?,
                Item::Folder(folder) => {
                    self.notes.budget.wanted()?;
                    let below = merge::level(inherited, &folder.folder.headers);
                    self.folders.push(&folder.folder);
                    self.items(&folder.items, &below)?;
                    self.folders.pop();
                }
            }
        }
        Ok(())
    }

    fn request(
        &mut self,
        request: &'a Request,
        inherited: &Inherited<'a>,
    ) -> Result<(), ExportError> {
        let title: Vec<&str> = self
            .folders
            .iter()
            .map(|folder| folder.name.as_str())
            .chain([request.name.as_str()])
            .collect();
        let size: usize = title.iter().map(|part| part.len() + 3).sum();
        self.notes.budget.take(size + request_bytes(request))?;
        let title = line(&title.join(" / "));
        if !self.folders.is_empty() {
            self.notes
                .add(&title, "the folder: its name is part of the request name");
        }
        let headers = merge::headers(inherited, request);
        self.notes
            .budget
            .take(headers.iter().map(|header| row_bytes(header)).sum())?;
        let (auth, _) = effective_auth(request, &self.folders, Some(&self.bundle.collection));
        write_request(
            &mut self.out,
            auth,
            headers,
            request,
            &title,
            &mut self.notes,
        );
        if self.out.len() > MAX_OUTPUT {
            return Err(ExportError::TooLarge);
        }
        Ok(())
    }
}

/// The folders that hold a request, each once, in the order of the tree.
fn used_folders<'a>(items: &'a [Item], found: &mut Vec<&'a FolderItem>) -> bool {
    let mut used = false;
    for item in items {
        match item {
            Item::Request(_) => used = true,
            Item::Folder(folder) => {
                let at = found.len();
                found.push(folder);
                if used_folders(&folder.items, found) {
                    used = true;
                } else {
                    found.truncate(at);
                }
            }
        }
    }
    used
}

/// Collection and folder variables as file variables; the first of a name wins.
fn variables(out: &mut String, bundle: &Bundle, notes: &mut Notes) -> Result<(), ExportError> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut folders = Vec::new();
    used_folders(&bundle.items, &mut folders);
    let levels = folders
        .iter()
        .map(|f| (&f.folder.variables, &f.secrets, f.folder.name.as_str()))
        .chain([(&bundle.collection.variables, &bundle.secrets, "")]);
    for (variables, secrets, at) in levels {
        notes.budget.wanted()?;
        for Variable { name, value } in variables {
            if seen.contains(name.as_str()) {
                continue;
            }
            let value = match value {
                VariableValue::Plain(value) => value,
                VariableValue::Secret => {
                    let known = secrets.iter().find(|s| s.name == *name);
                    match known.filter(|_| notes.options.include_secrets) {
                        Some(secret) => &secret.value,
                        None => continue,
                    }
                }
            };
            seen.insert(name);
            if value.contains(breaks_line) {
                notes.add(at, "a variable of several lines");
                continue;
            }
            if value.trim() != value {
                notes.add(at, "spaces around a variable's value");
            }
            if !at.is_empty() {
                notes.add(at, "folder variables are written for the whole file");
            }
            notes.budget.take(name.len() + value.len() + 4)?;
            out.push_str(&format!("@{name} = {value}\n"));
        }
    }
    if !seen.is_empty() {
        out.push('\n');
    }
    Ok(())
}

/// The `Authorization` line of Basic and Bearer; anything else is left out.
fn authorization(auth: &Auth, at: &str, notes: &mut Notes) -> Option<String> {
    let text = |value: &SecretValue| match value {
        SecretValue::Template(text) => text.clone(),
        SecretValue::Stored(_) => String::new(),
    };
    match auth {
        Auth::Inherit | Auth::None => None,
        Auth::Bearer { token } => {
            let token = exact(&text(token), at, "a token of several words or lines", notes);
            Some(format!("Bearer {token}"))
        }
        Auth::Basic {
            user_name,
            password,
        } => basic(user_name, &text(password), at, notes),
        _ => {
            notes.add(at, "authentication other than Basic and Bearer");
            None
        }
    }
}

/// `Basic user password` reads back only for two words; other literals go in base64.
fn basic(user: &str, password: &str, at: &str, notes: &mut Notes) -> Option<String> {
    let word = |part: &str| {
        !part.is_empty() && !part.contains(|c: char| c.is_whitespace() || breaks_line(c))
    };
    // `{{a}}` stays one word; `{{ a }}` does not.
    if word(user) && word(password) && !user.contains(':') {
        return Some(format!("Basic {user} {password}"));
    }
    let literal = |part: &str| vars::references(part).is_empty();
    if literal(user) && literal(password) && !user.contains(':') {
        let pair = STANDARD.encode(format!("{user}:{password}"));
        return Some(format!("Basic {pair}"));
    }
    notes.add(at, "Basic authentication the format can't hold");
    None
}

fn write_request(
    out: &mut String,
    auth: &Auth,
    merged: Vec<&Row>,
    request: &Request,
    title: &str,
    notes: &mut Notes,
) {
    let mut headers: Vec<Row> = merged.into_iter().cloned().collect();
    if headers.iter().any(|h| !h.enabled) || request.params.iter().any(|p| !p.enabled) {
        notes.add(title, "unchecked headers and parameters");
    }
    headers.retain(|h| h.enabled);
    out.push_str(&format!("### {title}\n"));
    if request.settings.follow_redirects == Some(false) {
        out.push_str("# @no-redirect\n");
    }
    if !request.description.is_empty() {
        notes.add(title, "the description");
    }
    let version = match request.settings.http_version {
        HttpVersion::Automatic => "",
        HttpVersion::Http11 => " HTTP/1.1",
    };
    let method = line(&request.method);
    let url = exact(&request.url, title, "parts of the URL", notes);
    if !any_method(&method, &url) {
        notes.add(title, "a method the format can't tell from the address");
    }
    if request.settings.follow_redirects == Some(true) {
        notes.add(title, "following redirects set to on");
    }
    out.push_str(&format!("{method} {url}{version}\n"));
    let typed =
        |headers: &[Row], name: &str| headers.iter().any(|h| h.name.eq_ignore_ascii_case(name));
    if let Some(value) = authorization(auth, title, notes)
        && !typed(&headers, "authorization")
    {
        headers.push(Row {
            name: "Authorization".to_owned(),
            value,
            enabled: true,
        });
    }
    let typed_body = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.clone());
    let body = body::write(&request.body, typed_body.as_deref(), title, notes);
    headers.extend(body.headers);
    for header in &headers {
        let name = line(&header.name);
        let value = exact(&header.value, title, "parts of a header value", notes);
        // A variable must not be able to put a line of its own there, nor `#` a comment or
        // the `###` that starts another request.
        if !is_header_name(&header.name) || name.starts_with('#') {
            notes.add(title, "a header with a name the format can't hold");
            continue;
        }
        out.push_str(&format!("{name}: {value}\n"));
    }
    if !body.text.is_empty() {
        out.push('\n');
        out.push_str(&body.text);
        out.push('\n');
    }
    out.push('\n');
}

/// `http-client.env.json`, and the private file when secrets are included.
fn environment_files(bundle: &Bundle, notes: &mut Notes) -> Result<Vec<ExportFile>, ExportError> {
    let options = notes.options;
    let mut public = Map::new();
    let mut private = Map::new();
    for environment in &bundle.environments {
        let (mut plain, mut secret) = (Map::new(), Map::new());
        for variable in &environment.environment.variables {
            match &variable.value {
                VariableValue::Plain(value) => {
                    notes.budget.take(variable.name.len() + value.len() + 128)?;
                    plain.insert(variable.name.clone(), json!(value));
                }
                VariableValue::Secret => {
                    let found = |s: &&Secret| s.name == variable.name && options.include_secrets;
                    if let Some(found) = environment.secrets.iter().find(found) {
                        notes
                            .budget
                            .take(variable.name.len() + found.value.len() + 128)?;
                        secret.insert(variable.name.clone(), json!(found.value));
                    }
                }
            }
        }
        let name = environment.environment.name.clone();
        if !secret.is_empty() {
            private.insert(name.clone(), Value::Object(secret));
        }
        public.insert(name, Value::Object(plain));
    }
    [
        ("http-client.env.json", public),
        ("http-client.private.env.json", private),
    ]
    .into_iter()
    .filter(|(_, map)| !map.is_empty())
    .map(|(name, map)| {
        Ok(ExportFile {
            name: name.to_owned(),
            bytes: notes.budget.json(&Value::Object(map))?,
        })
    })
    .collect()
}
