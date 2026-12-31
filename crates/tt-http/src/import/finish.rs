//! The pass every import ends with: limits, names, and everything that looks like a credential
//! moved out of what will be written to files.

pub(crate) mod secrets;

use std::collections::HashSet;

use super::bundle::{Bundle, FolderItem, Item, Secret};
use super::limits::{self, is_token, is_variable_name};
use super::report::{Report, cell, word};
use super::{ImportError, Seed};
use crate::assemble::is_header_name;
use crate::model::{Body, FieldValue, Request, Row, Variable};
use crate::store::files::render_new;
use crate::store::{MAX_DEPTH, MAX_REQUESTS};
use crate::vars;

const MAX_ENVIRONMENTS: usize = 200;
/// Unknown dynamic values named for one request; a file may hold millions.
const MAX_UNKNOWN: usize = 5;
/// With the requests, their `folder.toml` files and the environments this stays well inside
/// the entries the store reads.
const MAX_FOLDERS: usize = 5_000;
const DYNAMIC: [&str; 5] = [
    "$uuid",
    "$guid",
    "$timestamp",
    "$isoTimestamp",
    "$randomInt",
];

/// One line, bounded and without credentials of a URL; names that would escape a folder are
/// dealt with by the store's slugs.
fn name(text: &str, fallback: &str, report: &mut Report) -> String {
    let clean = cell(text);
    let cut: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limits::MAX_NAME)
        .collect();
    if clean != cut {
        report.add(&clean, "parts of a name that could hold a credential");
    }
    match clean.trim() {
        "" => fallback.to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

/// A file's method, header or URL never becomes more than that.
fn headers(headers: &mut Vec<Row>, at: &str, report: &mut Report) {
    headers.retain(|row| {
        let named = is_header_name(&row.name);
        let breaks = |text: &str| text.contains(['\r', '\n', '\0']);
        let ok = named && !breaks(&row.name) && !breaks(&row.value);
        if !ok {
            report.add(
                at,
                "a header with a line break or a name no header may have",
            );
        }
        ok
    });
}

fn variables(
    variables: &mut Vec<Variable>,
    secrets: &mut Vec<Secret>,
    at: &str,
    report: &mut Report,
) {
    variables.retain(|variable| {
        let ok = is_variable_name(&variable.name);
        if !ok {
            report.add(at, "a variable whose name can't be written as {{name}}");
        }
        ok
    });
    secrets.retain(|secret| is_variable_name(&secret.name));
}

fn request(request: &mut Request, at: &str, report: &mut Report) {
    if request.method.len() > limits::MAX_METHOD || !is_token(&request.method) {
        report.add(at, "a method that is not a word: GET is used");
        "GET".clone_into(&mut request.method);
    }
    if request.url.chars().any(char::is_control) {
        report.add(at, "control characters of the URL are percent-encoded");
        request.url = request
            .url
            .chars()
            .map(|c| {
                if c.is_control() {
                    format!("%{:02X}", u32::from(c))
                } else {
                    c.to_string()
                }
            })
            .collect();
    }
    headers(&mut request.headers, at, report);
}

/// Everything a file could use to say more than one thing, before secrets are looked for.
pub(crate) fn clean(bundle: &mut Bundle) {
    fn items(list: &mut [Item], report: &mut Report) {
        for item in list {
            match item {
                Item::Request(found) => {
                    let at = found.name.clone();
                    request(found, &at, report);
                }
                Item::Folder(found) => {
                    let at = found.folder.name.clone();
                    headers(&mut found.folder.headers, &at, report);
                    variables(&mut found.folder.variables, &mut found.secrets, &at, report);
                    items(&mut found.items, report);
                }
            }
        }
    }
    let report = &mut bundle.report;
    headers(&mut bundle.collection.headers, "collection", report);
    let list = &mut bundle.collection.variables;
    variables(list, &mut bundle.secrets, "collection", report);
    for environment in &mut bundle.environments {
        let at = environment.environment.name.clone();
        let list = &mut environment.environment.variables;
        variables(list, &mut environment.secrets, &at, report);
    }
    items(&mut bundle.items, report);
}

/// What an import has kept so far.
#[derive(Default)]
struct Kept {
    requests: usize,
    folders: usize,
}

/// Cuts folders nested too deep or above the limit, and requests above theirs.
fn limit(items: Vec<Item>, depth: usize, kept: &mut Kept, report: &mut Report) -> Vec<Item> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Item::Request(mut request) => {
                if kept.requests >= MAX_REQUESTS {
                    report.add(&request.name, "more than 5,000 requests");
                    continue;
                }
                kept.requests += 1;
                request.name = name(&request.name, "request", report);
                out.push(Item::Request(request));
            }
            Item::Folder(mut folder) => {
                folder.folder.name = name(&folder.folder.name, "folder", report);
                let items = std::mem::take(&mut folder.items);
                let too_deep = depth >= MAX_DEPTH;
                if too_deep || kept.folders >= MAX_FOLDERS {
                    let why = if too_deep {
                        "folders nest at most 10 deep: its content moved up"
                    } else {
                        "more than 5,000 folders: its content moved up"
                    };
                    report.add(&folder.folder.name, why);
                    out.extend(limit(items, depth, kept, report));
                } else {
                    kept.folders += 1;
                    folder.items = limit(items, depth + 1, kept, report);
                    out.push(Item::Folder(folder));
                }
            }
        }
    }
    out
}

fn texts(request: &Request) -> Vec<&str> {
    let mut texts = vec![request.url.as_str()];
    for row in &request.headers {
        texts.push(&row.value);
    }
    match &request.body {
        Body::None | Body::File { .. } => {}
        Body::Json(body) | Body::Text(body) | Body::Xml(body) => texts.push(&body.text),
        Body::Form(fields) | Body::Multipart(fields) => {
            texts.extend(fields.iter().map(|field| match &field.value {
                FieldValue::Text(text) | FieldValue::File(text) => text.as_str(),
            }));
        }
        Body::Graphql { query, variables } => texts.extend([query.as_str(), variables]),
    }
    texts
}

fn has_relative_file(body: &Body) -> bool {
    let relative =
        |path: &str| !(path.starts_with(['/', '\\']) || path.contains(':') || path.contains("{{"));
    match body {
        Body::File { file, .. } => relative(file),
        Body::Multipart(fields) => fields
            .iter()
            .any(|f| matches!(&f.value, FieldValue::File(path) if relative(path))),
        _ => false,
    }
}

/// Notes about one request.
fn inspect(request: &Request, at: &str, report: &mut Report) {
    let mut unknown = HashSet::new();
    let references = texts(request).into_iter().flat_map(vars::references);
    for reference in references {
        let name = reference.name;
        if !name.starts_with('$') || DYNAMIC.contains(&name) || !unknown.insert(name) {
            continue;
        }
        if unknown.len() > MAX_UNKNOWN {
            report.add(at, "more dynamic values that are not known");
            break;
        }
        report.add(at, format!("dynamic value {} is not known", word(name)));
    }
    if has_relative_file(&request.body) {
        report.add(
            at,
            "a file path is relative to the new collection folder: choose the file again",
        );
    }
}

fn walk(items: &mut Vec<Item>, at: &str, report: &mut Report) {
    items.retain_mut(|item| match item {
        Item::Request(request) => {
            let here = format!("{at}{}", request.name);
            inspect(request, &here, report);
            let ok = render_new(&**request).is_ok();
            if !ok {
                report.add(&here, "the request can't be written to a file");
            }
            ok
        }
        Item::Folder(folder) => {
            let here = format!("{at}{}/", folder.folder.name);
            let FolderItem { folder, items, .. } = &mut **folder;
            walk(items, &here, report);
            let ok = render_new(folder).is_ok();
            if !ok {
                report.add(&here, "the folder can't be written to a file");
            }
            ok
        }
    });
}

/// Variables set at more than one level are kept; say which one wins.
fn clashes(bundle: &Bundle, report: &mut Report) {
    let mut seen: HashSet<&str> = bundle
        .collection
        .variables
        .iter()
        .map(|v| v.name.as_str())
        .collect();
    let mut levels: Vec<&[Variable]> = Vec::new();
    let mut pending: Vec<&Item> = bundle.items.iter().collect();
    while let Some(item) = pending.pop() {
        if let Item::Folder(folder) = item {
            levels.push(&folder.folder.variables);
            pending.extend(&folder.items);
        }
    }
    // Environments are alternatives to one another: one name in two of them is no clash.
    let mut in_environments: HashSet<&str> = HashSet::new();
    for environment in &bundle.environments {
        in_environments.extend(
            environment
                .environment
                .variables
                .iter()
                .map(|v| v.name.as_str()),
        );
    }
    levels.sort_by_key(|level| level.len());
    let others = levels
        .into_iter()
        .flatten()
        .map(|v| v.name.as_str())
        .chain(in_environments);
    for variable in others {
        if !seen.insert(variable) {
            report.add(
                variable,
                "set at several levels and kept: environment, then folder, then collection wins",
            );
        }
    }
}

/// Makes what an importer built fit to be written.
pub(super) fn finish(mut bundle: Bundle, seed: Seed) -> Result<Bundle, ImportError> {
    let title = std::mem::take(&mut bundle.collection.name);
    bundle.collection.name = name(&title, "Imported", &mut bundle.report);
    let items = std::mem::take(&mut bundle.items);
    bundle.items = limit(items, 0, &mut Kept::default(), &mut bundle.report);
    if bundle.environments.len() > MAX_ENVIRONMENTS {
        bundle.environments.truncate(MAX_ENVIRONMENTS);
        bundle.report.add("", "more than 200 environments");
    }
    for environment in &mut bundle.environments {
        let title = &mut environment.environment.name;
        *title = name(title, "environment", &mut bundle.report);
    }
    clean(&mut bundle);
    secrets::move_out(&mut bundle, seed);

    let mut report = std::mem::take(&mut bundle.report);
    clashes(&bundle, &mut report);
    walk(&mut bundle.items, "", &mut report);
    render_new(&bundle.collection).map_err(|_| ImportError::Invalid("collection"))?;
    bundle.environments.retain(|environment| {
        let ok = render_new(&environment.environment).is_ok();
        if !ok {
            let name = &environment.environment.name;
            report.add(name, "the environment can't be written to a file");
        }
        ok
    });
    bundle.report = report;
    let nothing = bundle.items.is_empty()
        && bundle.environments.is_empty()
        && bundle.collection.variables.is_empty();
    if nothing {
        return Err(ImportError::Empty);
    }
    Ok(bundle)
}
