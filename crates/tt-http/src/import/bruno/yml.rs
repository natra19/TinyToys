//! OpenCollection `.yml`, as Bruno writes it.

use std::collections::HashMap;

use serde_json::Value;

use super::super::bundle::{Bundle, empty_request};
use super::super::limits::{
    self, MAX_FIELD, MAX_FILES, MAX_ROWS, MAX_URL, MAX_VALUE, MAX_VARIABLES,
};
use super::super::read::{self, field, flag, list, scalar};
use super::super::report::{Report, word};
use super::super::{ImportError, Secret};
use super::{Directory, Level, Place, add_environment, common, stem};
use crate::model::{
    Auth, Body, BodyField, FieldValue, Request, Row, TextBody, Variable, VariableValue,
};

/// A value is a scalar, or `{ type, data }`.
fn value_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::Object(object)) => object.get("data").map(scalar).unwrap_or_default(),
        Some(other) => scalar(other),
        None => String::new(),
    }
}

/// The text of a value, within its length and the budget.
fn bounded(value: Option<&Value>, max: usize, at: &str, report: &mut Report) -> String {
    let text = match value {
        Some(Value::Object(object)) => object.get("data"),
        other => other,
    };
    match text {
        Some(Value::String(text)) => limits::take(text, max, at, "name or value", report),
        other => value_of(other),
    }
}

/// The first `max` of a list; more are reported.
fn first<'a>(entries: &'a [Value], max: usize, at: &str, report: &mut Report) -> &'a [Value] {
    if entries.len() > max {
        report.add(at, "more than 1,000 rows or 2,000 variables");
    }
    &entries[..entries.len().min(max)]
}

fn rows(entries: &[Value], at: &str, report: &mut Report) -> Vec<Row> {
    first(entries, MAX_ROWS, at, report)
        .iter()
        .map(|entry| Row {
            name: bounded(entry.get("name"), MAX_FIELD, at, report),
            value: bounded(entry.get("value"), MAX_VALUE, at, report),
            enabled: !flag(entry, "disabled"),
        })
        .collect()
}

fn variables(entries: &[Value], at: &str, report: &mut Report) -> Vec<Variable> {
    let mut variables = Vec::new();
    for entry in first(entries, MAX_VARIABLES, at, report) {
        if flag(entry, "disabled") {
            report.add(at, "a disabled variable");
            continue;
        }
        let value = if flag(entry, "secret") {
            VariableValue::Secret
        } else {
            VariableValue::Plain(bounded(entry.get("value"), MAX_VALUE, at, report))
        };
        variables.push(Variable {
            name: bounded(entry.get("name"), MAX_FIELD, at, report),
            value,
        });
    }
    variables
}

fn auth(value: Option<&Value>, at: &str, report: &mut Report) -> Auth {
    let Some(value) = value else {
        return Auth::Inherit;
    };
    if let Value::String(kind) = value {
        return common::auth(kind, &|_| String::new(), at, report);
    }
    let kind = field(value, "type");
    let credential = |key: &str| {
        value
            .get("credentials")
            .map(|c| field(c, key))
            .unwrap_or_default()
    };
    let get = |key: &str| match (kind.as_str(), key) {
        ("oauth2", "grant_type") => field(value, "flow"),
        ("oauth2", "authorization_url") => field(value, "authorizationUrl"),
        ("oauth2", "access_token_url") => field(value, "accessTokenUrl"),
        ("oauth2", "client_id") => credential("clientId"),
        ("oauth2", "client_secret") => credential("clientSecret"),
        ("oauth2", "credentials_placement") => credential("placement"),
        _ => field(value, key),
    };
    let get = |key: &str| {
        Some(get(key))
            .filter(|v| v.len() <= MAX_FIELD)
            .unwrap_or_default()
    };
    common::auth(&kind, &get, at, report)
}

fn scripts(runtime: Option<&Value>, at: &str, report: &mut Report) {
    let Some(runtime) = runtime else {
        return;
    };
    for script in list(runtime, "scripts") {
        if !field(script, "code").trim().is_empty() {
            let kind = field(script, "type");
            report.script(at, &format!("{} script", word(&kind)));
        }
    }
    if !list(runtime, "assertions").is_empty() {
        report.add(at, "assertions");
    }
}

/// The settings of a folder or the collection, under `request`.
fn level(value: &Value, at: &str, report: &mut Report) -> Level {
    let empty = Value::Null;
    let request = value.get("request").unwrap_or(&empty);
    let info = value.get("info").unwrap_or(&empty);
    if !list(request, "scripts").is_empty() {
        report.script(at, "scripts");
    }
    if !list(request, "actions").is_empty() {
        report.add(at, "values taken from every response of a folder");
    }
    Level {
        name: field(info, "name"),
        seq: field(info, "seq").parse().unwrap_or(i64::MAX),
        auth: auth(request.get("auth"), at, report),
        headers: rows(list(request, "headers"), at, report),
        variables: variables(list(request, "variables"), at, report),
    }
}

pub(super) fn file(
    source: &str,
    place: &Place<'_>,
    bundle: &mut Bundle,
    root: &mut Directory,
) -> Result<(), ImportError> {
    let value = read::yaml(source)?;
    let leaf = stem(place.leaf);
    if place.environment {
        let name = Some(field(&value, "name"))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| leaf.to_owned());
        let list = variables(list(&value, "variables"), &name, &mut bundle.report);
        add_environment(bundle, &name, list, Vec::<Secret>::new());
    } else if leaf == "opencollection" && place.folders.is_empty() {
        let seq = root.level.seq;
        root.level = level(&value, "collection", &mut bundle.report);
        root.level.seq = seq;
    } else if leaf == "folder" {
        root.at(place.folders).level = level(&value, place.path, &mut bundle.report);
    } else if let Some((seq, request)) = request(&value, place, &mut bundle.report) {
        root.at(place.folders)
            .requests
            .push((seq, place.leaf.to_owned(), Box::new(request)));
    }
    Ok(())
}

fn request(value: &Value, place: &Place<'_>, report: &mut Report) -> Option<(i64, Request)> {
    let at = place.path;
    let empty = Value::Null;
    let info = value.get("info").unwrap_or(&empty);
    let graphql = field(info, "type") == "graphql";
    let section = value.get(if graphql { "graphql" } else { "http" });
    let Some(http) = section.or_else(|| value.get("http")) else {
        report.add(at, "not an HTTP request");
        return None;
    };
    let name = Some(limits::short(read::text_at(info, "name")))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| limits::short(stem(place.leaf)));
    let mut request = empty_request(&name);
    let method = read::text_at(http, "method");
    if !method.is_empty() {
        let method = limits::take(method, limits::MAX_METHOD, at, "method", report);
        request.method = method.to_ascii_uppercase();
    }
    let url = read::text_at(http, "url");
    request.headers = rows(list(http, "headers"), at, report);
    let mut paths = HashMap::new();
    for param in first(list(http, "params"), MAX_ROWS, at, report) {
        let name = bounded(param.get("name"), MAX_FIELD, at, report);
        let text = bounded(param.get("value"), MAX_URL, at, report);
        if read::text_at(param, "type") == "path" {
            if paths.len() < MAX_FILES {
                paths.entry(name).or_insert(text);
            }
        } else if flag(param, "disabled") {
            request.params.push(Row {
                name,
                value: text,
                enabled: false,
            });
        }
    }
    let filled =
        limits::fill_segments(url, |name| Some(limits::path_value(name, paths.get(name)?)));
    match filled.filter(|url| report.charge(url.len())) {
        Some(url) => request.url = url,
        None => report.add(at, "a very long URL"),
    }
    request.auth = auth(http.get("auth"), at, report);
    request.body = body(http.get("body"), graphql, at, report);
    let docs = value.get("docs");
    let docs = docs.and_then(|d| d.get("content")).or(docs);
    request.description = bounded(docs, MAX_URL, at, report);
    if let Some(settings) = value.get("settings") {
        request.settings.follow_redirects =
            settings.get("followRedirects").and_then(Value::as_bool);
        request.settings.timeout_ms = settings
            .get("timeout")
            .and_then(Value::as_u64)
            .and_then(|ms| u32::try_from(ms).ok())
            .filter(|&ms| ms > 0);
    }
    let runtime = value.get("runtime");
    scripts(runtime, at, report);
    if let Some(runtime) = runtime {
        if !list(runtime, "variables").is_empty() {
            report.add(at, "variables of one request");
        }
        for action in first(list(runtime, "actions"), MAX_ROWS, at, report) {
            let expression = action
                .pointer("/selector/expression")
                .map(scalar)
                .unwrap_or_default();
            let variable = action
                .pointer("/variable/name")
                .map(scalar)
                .unwrap_or_default();
            let known = field(action, "type") == "set-variable" && !flag(action, "disabled");
            match common::capture(&variable, &expression).filter(|_| known) {
                Some(capture) => request.captures.push(capture),
                None => report.add(at, "an extract rule with another expression"),
            }
        }
    }
    Some((field(info, "seq").parse().unwrap_or(i64::MAX), request))
}

fn body(value: Option<&Value>, graphql: bool, at: &str, report: &mut Report) -> Body {
    // A body with variants: the selected one.
    let value = match value {
        Some(Value::Array(variants)) => variants
            .iter()
            .find(|v| flag(v, "selected"))
            .and_then(|v| v.get("body")),
        other => other,
    };
    let Some(value) = value else {
        return Body::None;
    };
    if graphql {
        return Body::Graphql {
            query: field(value, "query"),
            variables: field(value, "variables"),
        };
    }
    let raw = TextBody {
        text: limits::take(
            read::text_at(value, "data"),
            super::super::MAX_INPUT,
            at,
            "body",
            report,
        ),
        content_type: None,
    };
    let entries = list(value, "data");
    match field(value, "type").as_str() {
        "" | "none" => Body::None,
        "json" => Body::Json(raw),
        "xml" => Body::Xml(raw),
        "text" | "sparql" => Body::Text(raw),
        "form-urlencoded" => Body::Form(
            rows(entries, at, report)
                .into_iter()
                .map(|row| BodyField {
                    name: row.name,
                    value: FieldValue::Text(row.value),
                    content_type: None,
                    enabled: row.enabled,
                })
                .collect(),
        ),
        "multipart-form" => {
            let mut fields = Vec::new();
            for entry in first(entries, MAX_ROWS, at, report) {
                let file = read::text_at(entry, "type") == "file";
                let name = bounded(entry.get("name"), MAX_FIELD, at, report);
                let kind = bounded(entry.get("contentType"), MAX_FIELD, at, report);
                let values: &[Value] = match entry.get("value") {
                    Some(Value::Array(values)) => values,
                    Some(other) => std::slice::from_ref(other),
                    None => &[],
                };
                if values.len() > MAX_FILES {
                    report.add(at, "more than 100 files of one form row");
                }
                for value in values.iter().take(MAX_FILES) {
                    // Each copy of the row is charged before it is made.
                    if fields.len() >= MAX_ROWS || !report.charge(name.len() + kind.len()) {
                        break;
                    }
                    let text = bounded(Some(value), MAX_VALUE, at, report);
                    fields.push(BodyField {
                        name: name.clone(),
                        value: if file {
                            FieldValue::File(text)
                        } else {
                            FieldValue::Text(text)
                        },
                        content_type: Some(kind.clone()).filter(|t| !t.is_empty()),
                        enabled: !flag(entry, "disabled"),
                    });
                }
            }
            Body::Multipart(fields)
        }
        "file" => match entries
            .iter()
            .find(|e| flag(e, "selected"))
            .or_else(|| entries.first())
        {
            Some(entry) => Body::File {
                file: field(entry, "filePath"),
                content_type: Some(field(entry, "contentType")).filter(|t| !t.is_empty()),
            },
            None => Body::None,
        },
        other => {
            report.add(at, format!("body of kind {}", word(other)));
            Body::None
        }
    }
}
