//! A body in the `.http` syntax. What the syntax would read as something else is left out.

use super::super::Notes;
use super::line;
use crate::model::{Body, BodyField, FieldValue, Row, TextBody};

const BOUNDARY: &str = "WebKitFormBoundary7MA4YWxkTrZu0gW";

#[derive(Default)]
pub(super) struct Written {
    /// To add behind the request's headers.
    pub headers: Vec<Row>,
    pub text: String,
}

fn header(name: &str, value: &str) -> Row {
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

/// A line that ends the request, starts a handler or (in a text body) names a file.
fn breaks(text: &str) -> bool {
    // Editors take a lone CR and the Unicode separators as line breaks too.
    text.split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
        .map(str::trim_start)
        .any(|l| {
            let marker = |mark: char| {
                l.strip_prefix(mark).is_some_and(|rest| {
                    rest.starts_with(|c: char| c.is_whitespace() || "{>@!".contains(c))
                })
            };
            l.starts_with("###") || marker('>') || marker('<')
        })
}

/// What a content type reads back as.
fn kind_of(content_type: &str) -> &'static str {
    let essence = content_type.split(';').next().unwrap_or_default();
    let essence = essence.trim().to_ascii_lowercase();
    match essence.as_str() {
        "multipart/form-data" => "multipart",
        "application/x-www-form-urlencoded" => "form",
        e if e.ends_with("json") => "json",
        e if e.ends_with("xml") => "xml",
        _ => "text",
    }
}

/// Form encoding that leaves `{{name}}` readable.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            ' ' => out.push('+'),
            '%' | '&' | '=' | '+' | '#' => out.push_str(&format!("%{:02X}", u32::from(c))),
            c if c.is_control() => out.push_str(&format!("%{:02X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

fn multipart(fields: &[BodyField], at: &str, notes: &mut Notes) -> String {
    let mut out = String::new();
    for field in fields {
        let (value, file) = match &field.value {
            FieldValue::Text(text) => {
                if text.contains('\r') {
                    notes.add(at, "Windows line breaks of the body: they become LF");
                }
                (text.replace("\r\n", "\n"), false)
            }
            FieldValue::File(path) => (line(path), true),
        };
        let name = line(&field.name);
        let bad = !field.enabled
            || name.contains(['"', ';'])
            || value.contains(BOUNDARY)
            || (!file && breaks(&value))
            || (file && value.is_empty());
        if bad {
            notes.add(at, "a multipart row that can't be written");
            continue;
        }
        out.push_str(&format!(
            "--{BOUNDARY}\nContent-Disposition: form-data; name=\"{name}\""
        ));
        if file {
            let file_name = value.rsplit(['/', '\\']).next().unwrap_or_default();
            out.push_str(&format!("; filename=\"{}\"", file_name.replace('"', "")));
        }
        out.push('\n');
        if let Some(content_type) = &field.content_type {
            out.push_str(&format!("Content-Type: {}\n", line(content_type)));
        }
        let marker = if file { "< " } else { "" };
        out.push_str(&format!("\n{marker}{value}\n"));
    }
    out.push_str(&format!("--{BOUNDARY}--"));
    out
}

/// `typed` is the request's own `Content-Type`.
pub(super) fn write(body: &Body, typed: Option<&str>, at: &str, notes: &mut Notes) -> Written {
    let mut written = Written::default();
    let content_type = |written: &mut Written, value: &str| {
        if typed.is_none() {
            written.headers.push(header("Content-Type", &line(value)));
        }
    };
    let raw =
        |written: &mut Written, body: &TextBody, kind: &str, default: &str, notes: &mut Notes| {
            let text = body.text.replace("\r\n", "\n");
            if breaks(&text) {
                notes.add(at, "a body with lines the format reads as something else");
                return;
            }
            if text != body.text {
                notes.add(at, "Windows line breaks of the body: they become LF");
            }
            if text.trim_end_matches([' ', '\t']).ends_with('\n') {
                notes.add(at, "blank lines at the end of the body");
            }
            if text.trim().is_empty() {
                notes.add(at, "an empty body");
                return;
            }
            let value = typed.or(body.content_type.as_deref()).unwrap_or(default);
            if kind_of(value) != kind {
                notes.add(
                    at,
                    "the kind of the body: its content type says another one",
                );
            }
            content_type(written, value);
            written.text = text;
        };
    match body {
        Body::None => {}
        Body::Json(text) => raw(&mut written, text, "json", "application/json", notes),
        Body::Xml(text) => raw(&mut written, text, "xml", "application/xml", notes),
        Body::Text(text) => raw(&mut written, text, "text", "text/plain", notes),
        Body::Form(fields) => {
            let pairs: Vec<String> = fields
                .iter()
                .filter_map(|field| match &field.value {
                    FieldValue::Text(value) if field.enabled => {
                        Some(format!("{}={}", encode(&field.name), encode(value)))
                    }
                    _ => {
                        notes.add(at, "a form row that can't be written");
                        None
                    }
                })
                .collect();
            if pairs.is_empty() {
                notes.add(at, "an empty body");
            }
            content_type(&mut written, "application/x-www-form-urlencoded");
            written.text = pairs.join("&");
        }
        Body::Multipart(fields) => {
            let value = format!("multipart/form-data; boundary={BOUNDARY}");
            written.headers.push(header("Content-Type", &value));
            written.text = multipart(fields, at, notes);
        }
        Body::File {
            file,
            content_type: kind,
        } => {
            if let Some(kind) = kind {
                content_type(&mut written, kind);
            }
            written.text = format!("< {}", line(file));
        }
        Body::Graphql { query, variables } => {
            written.headers.push(header("X-REQUEST-TYPE", "GraphQL"));
            // A blank line ends the query.
            let lines: Vec<&str> = query.lines().filter(|l| !l.trim().is_empty()).collect();
            written.text = lines.join("\n");
            if written.text != *query {
                notes.add(at, "blank lines or line endings of the GraphQL query");
            }
            if !variables.trim().is_empty() {
                written.text.push_str("\n\n");
                written.text.push_str(variables.trim());
            }
            if variables.trim() != variables {
                notes.add(at, "spaces around the GraphQL variables");
            }
            if breaks(&written.text) {
                notes.add(at, "a body with lines the format reads as something else");
                written = Written::default();
            }
        }
    }
    written
}
