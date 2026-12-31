//! One Postman request: URL, headers, body and auth.

use std::collections::HashMap;

use serde_json::Value;

use super::super::empty_request;
use super::super::limits::{self, MAX_FIELD, MAX_FILES, MAX_ROWS, MAX_URL, MAX_VALUE, Part};
use super::super::read::{self, field, flag, list, scalar};
use super::super::report::{Report, word};
use crate::model::{Body, BodyField, FieldValue, Request, Row, TextBody};

/// Marks the header TinyToys writes for the content type of a raw body.
pub(crate) const BODY_TYPE: &str = "tinytoys:body-type";

/// The text under `key`, within its length and the budget.
fn bounded(entry: &Value, key: &str, max: usize, at: &str, report: &mut Report) -> String {
    match entry.get(key) {
        Some(Value::String(text)) => limits::take(text, max, at, key, report),
        _ => field(entry, key),
    }
}

fn row(entry: &Value, at: &str, report: &mut Report) -> Option<Row> {
    let name = bounded(entry, "key", MAX_FIELD, at, report);
    (!name.is_empty()).then(|| Row {
        name,
        value: bounded(entry, "value", MAX_VALUE, at, report),
        enabled: !flag(entry, "disabled"),
    })
}

/// The first `MAX_ROWS` of a list; more are reported.
fn rows<'a>(entries: &'a [Value], at: &str, report: &mut Report) -> &'a [Value] {
    if entries.len() > MAX_ROWS {
        report.add(at, "more than 1,000 rows");
    }
    &entries[..entries.len().min(MAX_ROWS)]
}

/// `:name` segments of the path take the value of `url.variable`, or become a variable.
fn path_variables(base: &str, variables: &[Value]) -> Option<String> {
    if variables.is_empty() {
        return (base.len() <= MAX_URL).then(|| base.to_owned());
    }
    let mut known: HashMap<&str, &Value> = HashMap::new();
    for variable in variables {
        known
            .entry(read::text_at(variable, "key"))
            .or_insert(variable);
    }
    limits::fill_segments(base, |name| {
        let variable = known.get(name)?;
        let value = variable.get("value");
        let long = value
            .and_then(Value::as_str)
            .is_some_and(|v| v.len() > MAX_URL);
        let value = if long {
            String::new()
        } else {
            field(variable, "value")
        };
        Some(limits::path_value(name, &value))
    })
}

/// The URL built from its parts when there is no `raw`.
fn joined(value: &Value) -> String {
    let mut out = String::new();
    let protocol = field(value, "protocol");
    if !protocol.is_empty() {
        out = format!("{}://", word(&protocol));
    }
    let mut join = |key: &str, by: char, before: &str| {
        let parts = match value.get(key) {
            Some(Value::Array(parts)) => parts.as_slice(),
            Some(other) => std::slice::from_ref(other),
            None => &[],
        };
        for (at, part) in parts.iter().take(MAX_ROWS).enumerate() {
            if at == 0 {
                out.push_str(before);
            } else {
                out.push(by);
            }
            if out.len() <= MAX_URL {
                out.push_str(&scalar(part));
            }
        }
    };
    join("host", '.', "");
    join("port", ':', ":");
    join("path", '/', "/");
    out
}

/// The URL with the checked parameters, and the unchecked ones.
fn url(value: Option<&Value>, at: &str, report: &mut Report) -> (String, Vec<Row>) {
    let nothing = (String::new(), Vec::new());
    let Some(value) = value else {
        return nothing;
    };
    let Value::Object(_) = value else {
        let text = value.as_str().unwrap_or_default();
        return (limits::take(text, MAX_URL, at, "URL", report), Vec::new());
    };
    let raw = match value.get("raw").and_then(Value::as_str) {
        Some(raw) if !raw.is_empty() => limits::take(raw, MAX_URL, at, "URL", report),
        _ => joined(value),
    };
    let variables = list(value, "variable");
    let query = value.get("query").and_then(Value::as_array);
    let split = match query {
        Some(_) => raw.find(['?', '#']),
        None => raw.find('?'),
    };
    let (base, rest) = raw.split_at(split.unwrap_or(raw.len()));
    let Some(mut url) = path_variables(base, variables) else {
        report.add(at, "a very long URL");
        return nothing;
    };
    let Some(query) = query else {
        url.push_str(rest);
        return (url, Vec::new());
    };
    let (mut separator, mut unchecked) = ('?', Vec::new());
    for entry in rows(query, at, report) {
        let name = bounded(entry, "key", MAX_FIELD, at, report);
        let text = entry
            .get("value")
            .filter(|v| !v.is_null())
            .map(|_| bounded(entry, "value", MAX_URL, at, report));
        if flag(entry, "disabled") {
            unchecked.push(Row {
                name,
                value: text.unwrap_or_default(),
                enabled: false,
            });
            continue;
        }
        url.push(separator);
        separator = '&';
        // A `&` or `#` of one entry must not end it.
        url.push_str(&query_part(&name, Part::QueryName));
        if let Some(text) = text {
            url.push('=');
            url.push_str(&query_part(&text, Part::QueryValue));
        }
        if url.len() > MAX_URL {
            report.add(at, "a very long URL");
            return nothing;
        }
    }
    (url, unchecked)
}

/// Postman keeps query entries as typed, percent signs included: only what would end the
/// entry is encoded.
fn query_part(text: &str, part: Part) -> String {
    let mut out = text.replace('&', "%26").replace('#', "%23");
    if part == Part::QueryName {
        out = out.replace('=', "%3D");
    }
    out
}

fn headers(value: Option<&Value>, at: &str, report: &mut Report) -> (Vec<Row>, Option<String>) {
    let mut list = Vec::new();
    let mut body_type = None;
    match value {
        Some(Value::Array(entries)) => {
            for entry in rows(entries, at, report) {
                if read::text_at(entry, "description") == BODY_TYPE {
                    body_type = Some(bounded(entry, "value", MAX_FIELD, at, report));
                } else {
                    list.extend(row(entry, at, report));
                }
            }
        }
        // The old form: one `Name: value` a line.
        Some(Value::String(text)) => {
            for line in text.lines().take(MAX_ROWS) {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                list.push(Row {
                    name: limits::take(name.trim(), MAX_FIELD, at, "header name", report),
                    value: limits::take(value.trim(), MAX_VALUE, at, "header value", report),
                    enabled: true,
                });
            }
        }
        _ => {}
    }
    (list, body_type)
}

fn fields(entries: &[Value], at: &str, report: &mut Report) -> Vec<BodyField> {
    let mut fields: Vec<BodyField> = Vec::new();
    for entry in rows(entries, at, report) {
        let name = bounded(entry, "key", MAX_FIELD, at, report);
        let content_type =
            Some(bounded(entry, "contentType", MAX_FIELD, at, report)).filter(|t| !t.is_empty());
        let enabled = !flag(entry, "disabled");
        let file = read::text_at(entry, "type") == "file";
        let sources: &[Value] = match entry.get(if file { "src" } else { "value" }) {
            Some(Value::Array(paths)) if file => paths,
            Some(other) => std::slice::from_ref(other),
            None => &[],
        };
        if file && sources.iter().all(|s| scalar(s).is_empty()) {
            report.add(at, "a form row without its file");
            continue;
        }
        if sources.len() > MAX_FILES {
            report.add(at, "more than 100 files of one form row");
        }
        let mut push = |text: &str, report: &mut Report| {
            // Each copy of the row is charged before it is made.
            let kind = content_type.as_ref().map_or(0, String::len);
            if fields.len() >= MAX_ROWS || !report.charge(name.len() + text.len() + kind) {
                return;
            }
            if text.len() > MAX_VALUE {
                report.add(at, "a very long form value");
                return;
            }
            fields.push(BodyField {
                name: name.clone(),
                value: if file {
                    FieldValue::File(text.to_owned())
                } else {
                    FieldValue::Text(text.to_owned())
                },
                content_type: content_type.clone(),
                enabled,
            });
        };
        if sources.is_empty() {
            push("", report);
        }
        for source in sources.iter().take(MAX_FILES) {
            match source.as_str() {
                Some(text) => push(text, report),
                None => push(&scalar(source), report),
            }
        }
    }
    fields
}

fn body(
    value: Option<&Value>,
    content_type: Option<String>,
    at: &str,
    report: &mut Report,
) -> Body {
    let Some(body) = value.filter(|b| b.is_object()) else {
        return Body::None;
    };
    if flag(body, "disabled") {
        report.add(at, "the disabled body");
        return Body::None;
    }
    match field(body, "mode").as_str() {
        "raw" => {
            let language = body
                .pointer("/options/raw/language")
                .and_then(Value::as_str);
            let content_type = content_type.or_else(|| match language {
                Some("html") => Some("text/html".to_owned()),
                Some("javascript") => Some("application/javascript".to_owned()),
                _ => None,
            });
            let raw = read::text_at(body, "raw");
            let text = TextBody {
                text: limits::take(raw, super::super::MAX_INPUT, at, "body", report),
                content_type,
            };
            match language {
                // An empty body that says nothing of its type is no body.
                None if text.text.is_empty() && text.content_type.is_none() => Body::None,
                Some("json") => Body::Json(text),
                Some("xml") => Body::Xml(text),
                _ => Body::Text(text),
            }
        }
        "urlencoded" => Body::Form(fields(list(body, "urlencoded"), at, report)),
        "formdata" => Body::Multipart(fields(list(body, "formdata"), at, report)),
        "file" => {
            let file = body.pointer("/file/src").map(scalar).unwrap_or_default();
            if file.is_empty() {
                report.add(at, "a file body without its file");
                Body::None
            } else {
                Body::File { file, content_type }
            }
        }
        "graphql" => {
            let part = |key: &str| {
                body.get("graphql")
                    .map(|g| field(g, key))
                    .unwrap_or_default()
            };
            Body::Graphql {
                query: part("query"),
                variables: part("variables"),
            }
        }
        "" => Body::None,
        other => {
            report.add(at, format!("body of kind {}", word(other)));
            Body::None
        }
    }
}

pub(super) fn request(name: &str, value: &Value, at: &str, report: &mut Report) -> Request {
    let mut request = empty_request(name);
    if let Value::String(address) = value {
        request.url = limits::take(address, MAX_URL, at, "URL", report);
        return request;
    }
    let method = read::text_at(value, "method");
    if !method.is_empty() {
        request.method = limits::take(method, limits::MAX_METHOD, at, "method", report);
    }
    (request.url, request.params) = url(value.get("url"), at, report);
    if request.name.is_empty() {
        let shown = super::super::report::cell(&request.url);
        request.name = format!("{} {shown}", word(&request.method));
    }
    let (list_, body_type) = headers(value.get("header"), at, report);
    request.headers = list_;
    let described = |entries: &[Value]| {
        entries.iter().any(|e| {
            let text = read::text_at(e, "description");
            !text.is_empty() && text != BODY_TYPE
        })
    };
    let query = value.pointer("/url/query").and_then(Value::as_array);
    if described(list(value, "header")) || query.is_some_and(|q| described(q)) {
        report.add(at, "descriptions of headers and parameters");
    }
    request.body = body(value.get("body"), body_type, at, report);
    request.auth = super::auth::auth(value.get("auth"), at, report);
    let text = match value.get("description") {
        Some(Value::Object(object)) => object.get("content").and_then(Value::as_str),
        other => other.and_then(Value::as_str),
    };
    request.description =
        limits::take(text.unwrap_or_default(), MAX_URL, at, "description", report);
    request
}
