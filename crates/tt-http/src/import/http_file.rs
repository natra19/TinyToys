//! `.http` files (the JetBrains and REST Client syntax) and `http-client.env.json`.

mod body;

use std::collections::HashMap;

use serde_json::Value;

use super::bundle::{Bundle, EnvironmentItem, Item, Secret, empty_request};
use super::finish::finish;
use super::limits::{self, MAX_FIELD, MAX_ROWS, MAX_URL, MAX_VALUE, MAX_VARIABLES, is_token};
use super::read;
use super::report::{cell, word};

use super::{ImportError, Seed};
use crate::model::{Environment, FORMAT, Request, Row, Variable, VariableValue};
pub(super) use body::form;

const METHODS: [&str; 11] = [
    "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "TRACE", "QUERY", "CONNECT",
    "GRAPHQL",
];

/// `name` is the chosen file's name without its extension. Files it names are not read.
pub fn import(bytes: &[u8], name: &str, seed: Seed) -> Result<Bundle, ImportError> {
    let text = read::text(bytes)?.replace("\r\n", "\n");
    let mut bundle = Bundle::new(name);
    let mut block: Vec<&str> = Vec::new();
    let mut title = String::new();
    let mut variables = HashMap::new();
    for line in text.split('\n').chain(["###"]) {
        let Some(next) = line.strip_prefix("###") else {
            block.push(line);
            continue;
        };
        if bundle.report.is_full() {
            break;
        }
        if let Some(request) = request(&block, &title, &mut variables, &mut bundle) {
            bundle.items.push(Item::Request(Box::new(request)));
        }
        block.clear();
        title = limits::short(next.trim());
    }
    if bundle.items.is_empty() {
        return Err(ImportError::Empty);
    }
    finish(bundle, seed)
}

/// An `http-client.env.json`, or the private one, whose values are all secrets.
pub fn environments(bytes: &[u8], private: bool, seed: Seed) -> Result<Bundle, ImportError> {
    const WHAT: &str = "an http-client.env.json file";
    let value = read::json(&read::text(bytes)?)?;
    let Value::Object(environments) = &value else {
        return Err(ImportError::NotThisFormat(WHAT));
    };
    let mut bundle = Bundle::new("environments");
    if environments.len() > 200 {
        bundle.report.add("", "more than 200 environments");
    }
    for (name, values) in environments.iter().take(200) {
        let Value::Object(values) = values else {
            bundle.report.add(name, "not an environment");
            continue;
        };
        let (mut variables, mut secrets) = (Vec::new(), Vec::new());
        if values.len() > MAX_VARIABLES {
            bundle.report.add(name, "more than 2,000 variables");
        }
        for (key, value) in values.iter().take(MAX_VARIABLES) {
            if value.is_object() || value.is_array() {
                bundle.report.add(name, "a value that is not text");
                continue;
            }
            let key = limits::take(key, MAX_FIELD, name, "variable name", &mut bundle.report);
            let value = match value.as_str() {
                Some(text) => {
                    limits::take(text, MAX_VALUE, name, "variable value", &mut bundle.report)
                }
                None => read::scalar(value),
            };
            let value = if private {
                secrets.push(Secret {
                    name: key.clone(),
                    value,
                });
                VariableValue::Secret
            } else {
                VariableValue::Plain(value)
            };
            variables.push(Variable { name: key, value });
        }
        bundle.environments.push(EnvironmentItem {
            environment: Environment {
                format: FORMAT,
                name: limits::short(name),
                variables,
            },
            secrets,
        });
    }
    if bundle.environments.is_empty() {
        return Err(ImportError::NotThisFormat(WHAT));
    }
    finish(bundle, seed)
}

fn comment(line: &str) -> Option<&str> {
    let line = line.trim_start();
    line.strip_prefix('#')
        .or_else(|| line.strip_prefix("//"))
        .map(str::trim)
}

/// `@name = value`
fn file_variable(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.strip_prefix('@')?.split_once('=')?;
    let name = name.trim();
    (!name.is_empty() && !name.contains(char::is_whitespace)).then(|| (name, value.trim()))
}

/// What the lines before the request line say.
struct Head {
    name: String,
    follow_redirects: Option<bool>,
}

fn directive(text: &str, head: &mut Head, bundle: &mut Bundle) {
    let Some(text) = text.strip_prefix('@') else {
        return;
    };
    let (word_, rest) = text.split_once([' ', '\t', '=']).unwrap_or((text, ""));
    let rest = rest.trim_start_matches([' ', '\t', '=']).trim();
    match word_ {
        "name" if !rest.is_empty() => head.name = limits::short(rest),
        "no-redirect" => head.follow_redirects = Some(false),
        _ => bundle
            .report
            .add(&head.name, format!("the directive @{}", word(word_))),
    }
}

fn custom_method(word: &str) -> bool {
    word.len() > 1 && word.bytes().all(|b| b.is_ascii_uppercase() || b == b'-')
}

/// Any word before an address is a method, as `purge` in front of `https://`.
pub(crate) fn any_method(word: &str, rest: &str) -> bool {
    METHODS.contains(&word)
        || custom_method(word)
        || is_token(word) && (rest.starts_with("{{") || rest.contains("://"))
}

/// `[METHOD] url [HTTP/version]`
fn request_line(line: &str) -> (String, String, Option<&str>) {
    let line = line.trim();
    let (mut method, mut url) = ("GET", line);
    if let Some((first, rest)) = line.split_once([' ', '\t'])
        && any_method(first, rest.trim())
    {
        (method, url) = (first, rest.trim());
    } else if METHODS.contains(&line) {
        (method, url) = (line, "");
    }
    let version = url
        .rsplit_once([' ', '\t'])
        .filter(|(_, last)| last.starts_with("HTTP/"));
    match version {
        Some((rest, version)) => (method.to_owned(), rest.trim().to_owned(), Some(version)),
        None => (method.to_owned(), url.to_owned(), None),
    }
}

/// A file variable; a later one of the same name replaces it.
fn set_variable(
    name: &str,
    value: &str,
    at: &str,
    known: &mut HashMap<String, usize>,
    bundle: &mut Bundle,
) {
    let name = limits::take(name, MAX_FIELD, at, "variable name", &mut bundle.report);
    let value = limits::take(value, MAX_VALUE, at, "variable value", &mut bundle.report);
    let variables = &mut bundle.collection.variables;
    let value = VariableValue::Plain(value);
    if let Some(&index) = known.get(&name) {
        variables[index].value = value;
    } else if variables.len() < MAX_VARIABLES {
        known.insert(name.clone(), variables.len());
        variables.push(Variable { name, value });
    } else {
        bundle.report.add(at, "more than 2,000 variables");
    }
}

fn request(
    lines: &[&str],
    title: &str,
    variables: &mut HashMap<String, usize>,
    bundle: &mut Bundle,
) -> Option<Request> {
    let mut head = Head {
        name: title.to_owned(),
        follow_redirects: None,
    };
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim();
        if let Some(text) = comment(line) {
            directive(text, &mut head, bundle);
        } else if let Some((name, value)) = file_variable(line) {
            set_variable(name, value, &head.name, variables, bundle);
        } else if line.starts_with("> ") || line.starts_with(">{%") {
            bundle.report.script(&head.name, "response handler");
        } else if !line.is_empty() {
            break;
        }
        at += 1;
    }
    let mut line = (*lines.get(at)?).trim().to_owned();
    at += 1;
    while let Some(next) = lines.get(at).map(|l| l.trim()) {
        // No header starts with these; a path segment has to be indented to count.
        let continues = next.starts_with(['?', '&'])
            || lines[at].starts_with([' ', '\t']) && next.starts_with('/');
        if !continues {
            break;
        }
        if line.len() <= MAX_URL {
            line.push_str(next);
        }
        at += 1;
    }
    let (method, url, version) = request_line(&line);
    if head.name.is_empty() {
        head.name = format!("{} {}", word(&method), cell(&url));
    }
    let mut request = empty_request(&limits::short(&head.name));
    request.method = if method == "GRAPHQL" {
        "POST".to_owned()
    } else {
        method.clone()
    };
    request.url = limits::take(&url, MAX_URL, &head.name, "URL", &mut bundle.report);
    request.settings.follow_redirects = head.follow_redirects;
    if version == Some("HTTP/1.1") {
        request.settings.http_version = crate::model::HttpVersion::Http11;
    }
    while let Some(line) = lines.get(at).filter(|l| !l.trim().is_empty()) {
        at += 1;
        if comment(line).is_some() {
            continue;
        }
        match line.split_once(':') {
            Some((name, value)) if !name.trim().is_empty() => {
                if request.headers.len() >= MAX_ROWS {
                    bundle.report.add(&head.name, "more than 1,000 rows");
                    continue;
                }
                let report = &mut bundle.report;
                let at = &head.name;
                request.headers.push(Row {
                    name: limits::take(name.trim(), MAX_FIELD, at, "header name", report),
                    value: limits::take(value.trim(), MAX_VALUE, at, "header value", report),
                    enabled: true,
                });
            }
            _ => bundle.report.add(&head.name, "a line that is not a header"),
        }
    }
    let rest = lines.get(at + 1..).unwrap_or_default();
    body::read(&mut request, rest, method == "GRAPHQL", bundle);
    body::short_auth(&mut request);
    Some(request)
}
