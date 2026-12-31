//! HAR 1.2: one request per entry. Responses, cookies and timings are not requests.

use serde_json::Value;

use super::bundle::{Bundle, Item, empty_request};
use super::finish::finish;
use super::http_file::form;
use super::limits::{self, MAX_FIELD, MAX_ROWS, MAX_URL, MAX_VALUE};
use super::read::{self, list};
use super::report::{Report, cell};
use super::{ImportError, Seed};
use crate::model::{Body, BodyField, FieldValue, Request, Row, TextBody};

const MAX_ENTRIES: usize = 1_000;
/// Made by the connection; TinyToys sets its own.
const SKIPPED: [&str; 4] = ["host", "content-length", "connection", "transfer-encoding"];

/// `name` is the chosen file's name without its extension.
pub fn import(bytes: &[u8], name: &str, seed: Seed) -> Result<Bundle, ImportError> {
    let value = read::json(&read::text(bytes)?)?;
    let entries = value
        .pointer("/log/entries")
        .and_then(Value::as_array)
        .ok_or(ImportError::NotThisFormat("a HAR file"))?;
    let mut bundle = Bundle::new(name);
    if entries.len() > MAX_ENTRIES {
        bundle.report.add(name, "more than 1,000 entries");
    }
    for entry in entries.iter().take(MAX_ENTRIES) {
        let Some(source) = entry.get("request") else {
            bundle.report.add(name, "an entry without a request");
            continue;
        };
        if bundle.report.is_full() {
            break;
        }
        let request = request(source, &mut bundle);
        bundle.items.push(Item::Request(Box::new(request)));
    }
    if !bundle.items.is_empty() {
        bundle.report.add(name, "responses, cookies and timings");
    }
    finish(bundle, seed)
}

/// `METHOD /path`.
fn title(method: &str, url: &str) -> String {
    let url = cell(url);
    let path = url.split_once("://").map_or(url.as_str(), |(_, rest)| {
        rest.find('/').map_or("/", |at| &rest[at..])
    });
    format!("{method} {path}")
}

fn copy(value: &Value, key: &str, max: usize, at: &str, report: &mut Report) -> String {
    limits::take(read::text_at(value, key), max, at, key, report)
}

fn request(source: &Value, bundle: &mut Bundle) -> Request {
    let report = &mut bundle.report;
    let method = read::text_at(source, "method");
    let url = read::text_at(source, "url");
    let mut request = empty_request(&title(&limits::short(method), url));
    let at = request.name.clone();
    if !method.is_empty() {
        request.method = limits::take(method, limits::MAX_METHOD, &at, "method", report);
    }
    let url = url.split('#').next().unwrap_or_default();
    request.url = limits::take(url, MAX_URL, &at, "URL", report);
    let headers = list(source, "headers");
    if headers.len() > MAX_ROWS {
        report.add(&at, "more than 1,000 rows");
    }
    for header in headers.iter().take(MAX_ROWS) {
        let name = copy(header, "name", MAX_FIELD, &at, report);
        let lower = name.to_ascii_lowercase();
        if name.is_empty() || name.starts_with(':') || SKIPPED.contains(&lower.as_str()) {
            continue;
        }
        request.headers.push(Row {
            name,
            value: copy(header, "value", MAX_VALUE, &at, report),
            enabled: true,
        });
    }
    // A cookie list without its header still carries the cookies.
    let cookies = list(source, "cookies");
    let has_cookie = request
        .headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("cookie"));
    if !cookies.is_empty() && !has_cookie {
        let value: Vec<String> = cookies
            .iter()
            .take(MAX_ROWS)
            .map(|c| {
                let name = copy(c, "name", MAX_FIELD, &at, report);
                format!("{name}={}", copy(c, "value", MAX_FIELD, &at, report))
            })
            .collect();
        request.headers.push(Row {
            name: "Cookie".to_owned(),
            value: value.join("; "),
            enabled: true,
        });
    }
    request.body = body(source.get("postData"), &mut request.headers, &at, bundle);
    request
}

fn body(post: Option<&Value>, headers: &mut Vec<Row>, at: &str, bundle: &mut Bundle) -> Body {
    let Some(post) = post else {
        return Body::None;
    };
    let report = &mut bundle.report;
    let mime = copy(post, "mimeType", MAX_FIELD, at, report);
    let essence = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let text = read::text_at(post, "text");
    let params = list(post, "params");
    let typed = |name: &str| !name.eq_ignore_ascii_case("content-type");
    // `text` is what was sent. Browsers put form values into `params` still encoded, so the
    // text of a form is decoded here instead.
    if essence == "application/x-www-form-urlencoded"
        && !text.is_empty()
        && text.len() <= MAX_VALUE
        && let Some(fields) = form(&[text])
        && report.charge(text.len())
    {
        headers.retain(|h| typed(&h.name));
        return Body::Form(fields.into_iter().take(MAX_ROWS).collect());
    }
    if !params.is_empty() {
        let multipart = essence == "multipart/form-data";
        let mut fields = Vec::new();
        for param in params.iter().take(MAX_ROWS) {
            let file = copy(param, "fileName", MAX_FIELD, at, report);
            if !file.is_empty() {
                report.add(at, "the content of an uploaded file");
            }
            fields.push(BodyField {
                name: copy(param, "name", MAX_FIELD, at, report),
                value: if file.is_empty() {
                    FieldValue::Text(copy(param, "value", MAX_VALUE, at, report))
                } else {
                    FieldValue::File(file)
                },
                content_type: Some(copy(param, "contentType", MAX_FIELD, at, report))
                    .filter(|t| !t.is_empty()),
                enabled: true,
            });
        }
        // The type and its boundary are made anew.
        headers.retain(|h| typed(&h.name));
        return if multipart {
            Body::Multipart(fields)
        } else {
            Body::Form(fields)
        };
    }
    if text.is_empty() {
        return Body::None;
    }
    let has_type = headers.iter().any(|h| !typed(&h.name));
    let kept = TextBody {
        text: limits::take(text, super::MAX_INPUT, at, "body", report),
        content_type: Some(mime).filter(|m| !m.is_empty() && !has_type),
    };
    if essence.ends_with("json") {
        Body::Json(kept)
    } else if essence.ends_with("xml") {
        Body::Xml(kept)
    } else {
        Body::Text(kept)
    }
}
