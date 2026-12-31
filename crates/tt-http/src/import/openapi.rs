//! OpenAPI 3.0 to 3.2, JSON or YAML: one request per operation. Only references inside the file
//! are followed.

mod operation;
mod schema;

use serde_json::Value;

use super::bundle::{self, Bundle, Item};
use super::finish::finish;
use super::limits::{self, MAX_METHOD, MAX_URL};
use super::read::{self, field, list};
use super::{ImportError, Seed};
use crate::model::{Variable, VariableValue};

const METHODS: [&str; 9] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace", "query",
];
const MAX_OPERATIONS: usize = 5_000;
pub fn import(bytes: &[u8], seed: Seed) -> Result<Bundle, ImportError> {
    let root = read::json_or_yaml(&read::text(bytes)?)?;
    if root.get("swagger").is_some() {
        return Err(ImportError::Swagger2);
    }
    if !field(&root, "openapi").starts_with("3.") {
        return Err(ImportError::NotThisFormat("an OpenAPI 3 description"));
    }
    let title = root.pointer("/info/title").and_then(Value::as_str);
    let title = limits::short(title.unwrap_or_default());
    let mut bundle = Bundle::new(&title);
    base_url(&root, &mut bundle);
    let mut context = operation::Context::new(&root);
    bundle.collection.auth = context.auth(root.get("security"), &title, &mut bundle.report);
    let mut folders: Vec<(String, Vec<Item>)> = Vec::new();
    let mut untagged = Vec::new();
    let mut count = 0;
    let paths = root.get("paths").and_then(Value::as_object);
    for (path, item) in paths.into_iter().flatten() {
        if bundle.report.is_full() {
            break;
        }
        if path.len() > MAX_URL {
            bundle.report.add(path, "a very long path");
            continue;
        }
        let item = context.deref(item, path, &mut bundle.report);
        for (method, operation) in operations(item) {
            if count == MAX_OPERATIONS || bundle.report.is_full() {
                bundle.report.add(path, "operations: there are too many");
                break;
            }
            count += 1;
            let request = context.request(path, &method, item, operation, &mut bundle.report);
            if operation.get("callbacks").is_some() {
                bundle.report.add(&request.name, "callbacks");
            }
            let tag = list(operation, "tags")
                .first()
                .and_then(Value::as_str)
                .map(limits::short);
            let into = match tag.filter(|t| !t.is_empty()) {
                Some(tag) => {
                    let at = folders.iter().position(|f| f.0 == tag).unwrap_or_else(|| {
                        folders.push((tag, Vec::new()));
                        folders.len() - 1
                    });
                    &mut folders[at].1
                }
                None => &mut untagged,
            };
            into.push(Item::Request(Box::new(request)));
        }
    }
    if root.get("webhooks").is_some() {
        bundle.report.add(&title, "webhooks");
    }
    bundle.items = folders
        .into_iter()
        .map(|(name, items)| Item::Folder(Box::new(bundle::folder(&name, items))))
        .chain(untagged)
        .collect();
    if count == 0 {
        return Err(ImportError::Empty);
    }
    finish(bundle, seed)
}

/// The fixed methods and, since 3.2, `additionalOperations`.
fn operations(item: &Value) -> Vec<(String, &Value)> {
    let fixed = METHODS
        .iter()
        .filter_map(|m| Some((m.to_ascii_uppercase(), item.get(m)?)));
    let more = item
        .get("additionalOperations")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .take(20)
        .filter(|(method, _)| method.len() <= MAX_METHOD)
        .map(|(method, operation)| (method.clone(), operation));
    fixed.chain(more).collect()
}

/// The first server, its variables filled with their defaults, as `{{baseUrl}}`.
fn base_url(root: &Value, bundle: &mut Bundle) {
    let server = list(root, "servers").first();
    let template = server.map_or("", |s| read::text_at(s, "url"));
    let variables = server.and_then(|s| s.get("variables"));
    // One pass: what a default holds is not looked at again.
    let mut url = String::new();
    let mut rest = if template.len() > MAX_URL {
        ""
    } else {
        template
    };
    while let Some((before, after)) = rest.split_once('{') {
        url.push_str(before);
        let value = after.split_once('}').and_then(|(name, after)| {
            let value = variables?.get(name)?.get("default")?.as_str()?;
            Some((value, after))
        });
        match value {
            Some((value, after)) if url.len() + value.len() <= MAX_URL => {
                url.push_str(value);
                rest = after;
            }
            _ => {
                url.push('{');
                rest = after;
            }
        }
    }
    url.push_str(rest);
    while url.ends_with('/') {
        url.pop();
    }
    if !url.contains("://") {
        bundle
            .report
            .add("baseUrl", "no server with a full address: set baseUrl");
    }
    if list(root, "servers").len() > 1 {
        bundle.report.add("baseUrl", "other servers");
    }
    bundle.collection.variables.push(Variable {
        name: "baseUrl".to_owned(),
        value: VariableValue::Plain(url),
    });
}
