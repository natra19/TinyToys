//! Postman collection v2.0 and v2.1, and environment files.

mod auth;
mod request;

use serde_json::Value;

use super::bundle::{self, Bundle, EnvironmentItem, Item, Secret};
use super::finish::finish;
use super::limits::{self, MAX_FIELD, MAX_VALUE, MAX_VARIABLES};
use super::report::word;
use super::{ImportError, Seed, read};
use crate::model::{Environment, FORMAT, Variable, VariableValue};

/// A collection, or an environment (which gives a bundle holding only that).
pub fn import(bytes: &[u8], seed: Seed) -> Result<Bundle, ImportError> {
    let value = read::json(&read::text(bytes)?)?;
    if let Some(info) = value.get("info").filter(|info| info.is_object()) {
        let schema = read::field(info, "schema");
        if !schema.is_empty() && !schema.contains("/v2.") {
            return Err(ImportError::NotThisFormat("a Postman 2.1 collection"));
        }
        return finish(collection(&value, info), seed);
    }
    if value.get("values").is_some_and(Value::is_array) {
        return finish(environment(&value), seed);
    }
    Err(ImportError::NotThisFormat(
        "a Postman 2.1 collection or environment",
    ))
}

fn environment(value: &Value) -> Bundle {
    let name = limits::short(read::text_at(value, "name"));
    let mut bundle = Bundle::new(&name);
    let (variables, secrets) =
        variables(read::list(value, "values"), "enabled", &name, &mut bundle);
    bundle.environments.push(EnvironmentItem {
        environment: Environment {
            format: FORMAT,
            name,
            variables,
        },
        secrets,
    });
    bundle
}

/// Variables of a list. `switch` is `enabled` in environments and `disabled` elsewhere.
fn variables(
    list: &[Value],
    switch: &str,
    at: &str,
    bundle: &mut Bundle,
) -> (Vec<Variable>, Vec<Secret>) {
    let (mut variables, mut secrets) = (Vec::new(), Vec::new());
    for entry in list {
        if variables.len() >= MAX_VARIABLES {
            bundle.report.add(at, "more than 2,000 variables");
            break;
        }
        let mut key = read::text_at(entry, "key");
        if key.is_empty() {
            key = read::text_at(entry, "id");
        }
        let off = match switch {
            "enabled" => entry.get("enabled").and_then(Value::as_bool) == Some(false),
            _ => read::flag(entry, "disabled"),
        };
        if key.is_empty() || off {
            if off {
                bundle.report.add(at, "a disabled variable");
            }
            continue;
        }
        let name = limits::take(key, MAX_FIELD, at, "variable name", &mut bundle.report);
        let value = match entry.get("value") {
            Some(Value::String(text)) => {
                limits::take(text, MAX_VALUE, at, "variable value", &mut bundle.report)
            }
            _ => read::field(entry, "value"),
        };
        if name.is_empty() {
            continue;
        }
        let value = if read::text_at(entry, "type") == "secret" {
            if !value.is_empty() {
                secrets.push(Secret {
                    name: name.clone(),
                    value,
                });
            }
            VariableValue::Secret
        } else {
            VariableValue::Plain(value)
        };
        variables.push(Variable { name, value });
    }
    (variables, secrets)
}

fn scripts(value: &Value, at: &str, bundle: &mut Bundle) {
    for event in read::list(value, "event") {
        let lines = event.pointer("/script/exec");
        let empty = match lines {
            Some(Value::Array(lines)) => lines.iter().all(|l| read::scalar(l).trim().is_empty()),
            Some(text) => read::scalar(text).trim().is_empty(),
            None => event.pointer("/script/src").is_none(),
        };
        if !empty {
            let what = match read::field(event, "listen").as_str() {
                "test" => "test script",
                "prerequest" => "pre-request script",
                _ => "script",
            };
            bundle.report.script(at, what);
        }
    }
}

fn collection(value: &Value, info: &Value) -> Bundle {
    let name = limits::short(read::text_at(info, "name"));
    let mut bundle = Bundle::new(&name);
    let (vars, secrets) = variables(
        read::list(value, "variable"),
        "disabled",
        &name,
        &mut bundle,
    );
    bundle.collection.variables = vars;
    bundle.secrets = secrets;
    bundle.collection.auth = auth::auth(value.get("auth"), &name, &mut bundle.report);
    scripts(value, &name, &mut bundle);
    if info.get("description").is_some_and(|d| !d.is_null()) {
        bundle.report.add(&name, "the collection's description");
    }
    bundle.items = items(read::list(value, "item"), "", &mut bundle);
    bundle
}

/// Recursion is bounded by the depth limit of the JSON.
fn items(list: &[Value], at: &str, bundle: &mut Bundle) -> Vec<Item> {
    let mut out = Vec::new();
    for entry in list {
        if bundle.report.is_full() {
            break;
        }
        let name = limits::short(read::text_at(entry, "name"));
        let here = limits::join(at, &name);
        scripts(entry, &here, bundle);
        if let Some(children) = entry.get("item").and_then(Value::as_array) {
            let inner = items(children, &limits::join(&here, "/"), bundle);
            let mut folder = bundle::folder(&name, inner);
            let (vars, secrets) =
                variables(read::list(entry, "variable"), "disabled", &here, bundle);
            folder.folder.variables = vars;
            folder.secrets = secrets;
            folder.folder.auth = auth::auth(entry.get("auth"), &here, &mut bundle.report);
            if entry.get("description").is_some_and(|d| !d.is_null()) {
                bundle.report.add(&here, "the folder's description");
            }
            if bundle.report.charge(name.len()) {
                out.push(Item::Folder(Box::new(folder)));
            }
        } else if let Some(definition) = entry.get("request") {
            if !read::list(entry, "response").is_empty() {
                bundle.report.add(&here, "saved example responses");
            }
            for key in ["proxy", "certificate"] {
                if definition.get(key).is_some_and(|v| !v.is_null()) {
                    bundle.report.add(&here, format!("{} settings", word(key)));
                }
            }
            let mut request = request::request(&name, definition, &here, &mut bundle.report);
            let behaviour = entry.get("protocolProfileBehavior");
            if let Some(follow) = behaviour.and_then(|b| b.get("followRedirects")) {
                request.settings.follow_redirects = follow.as_bool();
            }
            if bundle.report.charge(name.len()) {
                out.push(Item::Request(Box::new(request)));
            }
        } else {
            bundle.report.add(&here, "an item without a request");
        }
    }
    out
}
