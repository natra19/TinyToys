//! The `.bru` syntax: named blocks of `key: value` lines, text or lists. Read line by line.

use std::collections::HashMap;

use super::super::Secret;
use super::super::bundle::{Bundle, empty_request};
use super::super::limits::{
    self, MAX_FIELD, MAX_FILES, MAX_ROWS, MAX_URL, MAX_VALUE, MAX_VARIABLES,
};
use super::super::report::Report;
use super::{Directory, Level, Place, add_environment, common, stem};
use crate::model::{Body, BodyField, FieldValue, Request, Row, TextBody, Variable, VariableValue};

struct Block<'a> {
    name: &'a str,
    lines: Vec<&'a str>,
}

struct Pair {
    key: String,
    value: String,
    enabled: bool,
    content_type: Option<String>,
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    let mut lines = text.split('\n');
    while let Some(line) = lines.next() {
        let line = line.trim_end();
        let (name, end) = if let Some(name) = line.strip_suffix('{') {
            (name, "}")
        } else if let Some(name) = line.strip_suffix('[') {
            (name, "]")
        } else {
            continue;
        };
        let lines = lines.by_ref().take_while(|l| l.trim_end() != end).collect();
        blocks.push(Block {
            name: name.trim(),
            lines,
        });
    }
    blocks
}

fn dedent(line: &str, by: usize) -> &str {
    let spaces = line.bytes().take(by).take_while(|&b| b == b' ').count();
    &line[spaces..]
}

fn text(lines: &[&str]) -> String {
    lines
        .iter()
        .map(|l| dedent(l, 2))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A `key` or `"quoted key"` and what follows its colon.
fn split_key(line: &str) -> Option<(String, &str)> {
    let Some(rest) = line.strip_prefix('"') else {
        let (key, value) = line.split_once(':')?;
        return Some((key.trim().to_owned(), value.trim()));
    };
    let mut key = String::new();
    let mut chars = rest.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => key.push(chars.next()?.1),
            '"' => {
                let value = rest[at + 1..].trim_start().strip_prefix(':')?;
                return Some((key, value.trim()));
            }
            c => key.push(c),
        }
    }
    None
}

fn pairs(lines: &[&str]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut lines = lines.iter().map(|l| l.trim());
    while let Some(line) = lines.next() {
        // An annotation; a quoted `'''` argument may run over lines.
        if line.starts_with('@') && !line.contains(':') || line.starts_with("@description(") {
            if line.matches("'''").count() == 1 {
                for more in lines.by_ref() {
                    if more.contains("'''") {
                        break;
                    }
                }
            }
            continue;
        }
        let (enabled, line) = match line.strip_prefix('~') {
            Some(rest) => (false, rest),
            None => (true, line),
        };
        let Some((key, value)) = split_key(line) else {
            continue;
        };
        let mut value = value.to_owned();
        let mut content_type = None;
        if value == "'''" {
            let mut parts = Vec::new();
            for more in lines.by_ref() {
                if let Some(rest) = more.strip_prefix("'''") {
                    content_type = annotated_type(rest).1;
                    break;
                }
                parts.push(more);
            }
            value = parts.join("\n");
        } else {
            let (rest, kind) = annotated_type(&value);
            if kind.is_some() {
                value = rest.to_owned();
                content_type = kind;
            }
        }
        pairs.push(Pair {
            key,
            value,
            enabled,
            content_type,
        });
    }
    pairs
}

/// Splits a trailing `@contentType(type)` off.
fn annotated_type(value: &str) -> (&str, Option<String>) {
    match value.rsplit_once("@contentType(") {
        Some((rest, kind)) if kind.ends_with(')') => (
            rest.trim_end(),
            Some(kind.trim_end_matches(')').to_owned()).filter(|k| !k.is_empty()),
        ),
        _ => (value, None),
    }
}

fn find<'a, 'b>(blocks: &'b [Block<'a>], name: &str) -> Option<&'b Block<'a>> {
    blocks.iter().find(|b| b.name == name)
}

fn dictionary(blocks: &[Block<'_>], name: &str) -> Vec<Pair> {
    find(blocks, name).map_or_else(Vec::new, |b| pairs(&b.lines))
}

fn get(pairs: &[Pair], key: &str) -> String {
    pairs
        .iter()
        .find(|p| p.key == key && p.enabled)
        .map(|p| p.value.clone())
        .unwrap_or_default()
}

/// The first `max` pairs of a block, each within its length and the budget.
fn bounded(
    blocks: &[Block<'_>],
    name: &str,
    max: usize,
    at: &str,
    report: &mut Report,
) -> Vec<Pair> {
    let mut pairs = dictionary(blocks, name);
    if pairs.len() > max {
        report.add(at, "more than 1,000 rows or 2,000 variables");
        pairs.truncate(max);
    }
    pairs.retain(|p| {
        let kind = p.content_type.as_ref().map_or(0, String::len);
        let long = p.key.len() > MAX_FIELD || p.value.len() > MAX_VALUE || kind > MAX_FIELD;
        if long {
            report.add(at, "a very long name, value or content type");
        }
        !long && report.charge(p.key.len() + p.value.len() + kind)
    });
    pairs
}

fn rows(blocks: &[Block<'_>], name: &str, at: &str, report: &mut Report) -> Vec<Row> {
    bounded(blocks, name, MAX_ROWS, at, report)
        .into_iter()
        .map(|p| Row {
            name: p.key,
            value: p.value,
            enabled: p.enabled,
        })
        .collect()
}

fn variables(blocks: &[Block<'_>], name: &str, at: &str, report: &mut Report) -> Vec<Variable> {
    let mut variables = Vec::new();
    for pair in bounded(blocks, name, MAX_VARIABLES, at, report) {
        if !pair.enabled {
            report.add(at, "a disabled variable");
            continue;
        }
        variables.push(Variable {
            name: pair.key.trim_start_matches('@').to_owned(),
            value: VariableValue::Plain(pair.value),
        });
    }
    variables
}

fn notes(blocks: &[Block<'_>], at: &str, report: &mut Report) {
    for block in blocks {
        let empty = block.lines.iter().all(|l| l.trim().is_empty());
        if empty {
            continue;
        }
        match block.name {
            "script:pre-request" => report.script(at, "pre-request script"),
            "script:post-response" => report.script(at, "post-response script"),
            "tests" => report.script(at, "tests"),
            "assert" => report.add(at, "assertions"),
            "docs" => report.add(at, "documentation"),
            _ => {}
        }
    }
}

fn auth_of(blocks: &[Block<'_>], kind: &str, at: &str, report: &mut Report) -> crate::model::Auth {
    let values = dictionary(blocks, &format!("auth:{kind}"));
    let field = |key: &str| {
        let value = get(&values, key);
        if value.len() > MAX_FIELD {
            String::new()
        } else {
            value
        }
    };
    common::auth(kind, &field, at, report)
}

fn level(blocks: &[Block<'_>], at: &str, report: &mut Report) -> Level {
    let meta = dictionary(blocks, "meta");
    let mode = get(&dictionary(blocks, "auth"), "mode");
    notes(blocks, at, report);
    if find(blocks, "vars:post-response").is_some() {
        report.add(at, "values taken from every response of a folder");
    }
    Level {
        name: get(&meta, "name"),
        seq: get(&meta, "seq").parse().unwrap_or(i64::MAX),
        auth: auth_of(blocks, &mode, at, report),
        headers: rows(blocks, "headers", at, report),
        variables: variables(blocks, "vars:pre-request", at, report),
    }
}

fn environment(blocks: &[Block<'_>], name: &str, bundle: &mut Bundle) {
    let mut list = variables(blocks, "vars", name, &mut bundle.report);
    let secrets: Vec<Secret> = Vec::new();
    if let Some(block) = find(blocks, "vars:secret") {
        let names = block.lines.iter().flat_map(|l| l.split(','));
        let names = names.take(MAX_VARIABLES);
        for secret in names.map(str::trim).filter(|n| !n.is_empty()) {
            if secret.starts_with('~') {
                bundle.report.add(name, "a disabled variable");
            } else if !secret.starts_with('@') {
                list.push(Variable {
                    name: secret.to_owned(),
                    value: VariableValue::Secret,
                });
            }
        }
    }
    add_environment(bundle, name, list, secrets);
}

pub(super) fn file(source: &str, place: &Place<'_>, bundle: &mut Bundle, root: &mut Directory) {
    let blocks = blocks(source);
    if place.environment {
        environment(&blocks, stem(place.leaf), bundle);
    } else if place.leaf == "collection.bru" && place.folders.is_empty() {
        let seq = root.level.seq;
        root.level = level(&blocks, "collection", &mut bundle.report);
        root.level.seq = seq;
    } else if place.leaf == "folder.bru" {
        let at = place.path;
        root.at(place.folders).level = level(&blocks, at, &mut bundle.report);
    } else if let Some((seq, request)) = request(&blocks, place, &mut bundle.report) {
        root.at(place.folders)
            .requests
            .push((seq, place.leaf.to_owned(), Box::new(request)));
    }
}

fn request(blocks: &[Block<'_>], place: &Place<'_>, report: &mut Report) -> Option<(i64, Request)> {
    let at = place.path;
    let meta = dictionary(blocks, "meta");
    let kind = get(&meta, "type");
    let methods = [
        "get", "post", "put", "patch", "delete", "options", "head", "trace", "connect", "http",
    ];
    let Some(line) = blocks.iter().find(|b| methods.contains(&b.name)) else {
        report.add(at, "not an HTTP request");
        return None;
    };
    if !matches!(kind.as_str(), "" | "http" | "graphql") {
        report.add(at, "not an HTTP request");
        return None;
    }
    let name = Some(get(&meta, "name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| stem(place.leaf).to_owned());
    let name = limits::short(&name);
    let line_values = pairs(&line.lines);
    let mut request = empty_request(&name);
    request.method = if line.name == "http" {
        get(&line_values, "method")
    } else {
        line.name.to_ascii_uppercase()
    };
    let url = get(&line_values, "url");
    request.headers = rows(blocks, "headers", at, report);
    let mut params = rows(blocks, "params:query", at, report);
    if params.is_empty() {
        params = rows(blocks, "query", at, report);
    }
    let mut paths = HashMap::new();
    for path in dictionary(blocks, "params:path")
        .into_iter()
        .take(MAX_FILES)
    {
        paths.entry(path.key).or_insert(path.value);
    }
    let filled = limits::fill_segments(&url, |name| {
        let value = paths.get(name)?;
        let value = if value.len() > MAX_URL { "" } else { value };
        Some(limits::path_value(name, value))
    });
    match filled.filter(|url| report.charge(url.len())) {
        Some(url) => request.url = url,
        None => report.add(at, "a very long URL"),
    }
    // Checked parameters are already in the URL.
    request.params = params.into_iter().filter(|p| !p.enabled).collect();
    request.auth = auth_of(blocks, &get(&line_values, "auth"), at, report);
    request.body = body(blocks, &get(&line_values, "body"), at, report);
    notes(blocks, at, report);
    if find(blocks, "vars:pre-request").is_some() {
        report.add(at, "variables of one request");
    }
    for pair in bounded(blocks, "vars:post-response", MAX_ROWS, at, report) {
        let variable = pair.key.trim_start_matches('@');
        match common::capture(variable, &pair.value).filter(|_| pair.enabled) {
            Some(capture) => request.captures.push(capture),
            None => report.add(at, "an extract rule with another expression"),
        }
    }
    Some((get(&meta, "seq").parse().unwrap_or(i64::MAX), request))
}

fn file_path(value: &str) -> Option<&str> {
    value.strip_prefix("@file(")?.strip_suffix(')')
}

fn body(blocks: &[Block<'_>], mode: &str, at: &str, report: &mut Report) -> Body {
    let raw = |name: &str| TextBody {
        text: find(blocks, name).map_or_else(String::new, |b| text(&b.lines)),
        content_type: None,
    };
    let field = |p: Pair, value: FieldValue| BodyField {
        name: p.key,
        value,
        content_type: p.content_type,
        enabled: p.enabled,
    };
    match mode {
        "" | "none" => Body::None,
        "json" if find(blocks, "body:json").is_some() => Body::Json(raw("body:json")),
        "json" => Body::Json(raw("body")),
        "text" => Body::Text(raw("body:text")),
        "xml" => Body::Xml(raw("body:xml")),
        "sparql" => Body::Text(raw("body:sparql")),
        "graphql" => Body::Graphql {
            query: raw("body:graphql").text,
            variables: raw("body:graphql:vars").text,
        },
        "formUrlEncoded" | "form-urlencoded" => Body::Form(
            bounded(blocks, "body:form-urlencoded", MAX_ROWS, at, report)
                .into_iter()
                .map(|p| {
                    let value = FieldValue::Text(p.value.clone());
                    field(p, value)
                })
                .collect(),
        ),
        "multipartForm" | "multipart-form" => {
            let mut fields = Vec::new();
            for pair in bounded(blocks, "body:multipart-form", MAX_ROWS, at, report) {
                match file_path(&pair.value) {
                    Some(paths) => {
                        if paths.split('|').nth(MAX_FILES).is_some() {
                            report.add(at, "more than 100 files of one form row");
                        }
                        for path in paths.split('|').take(MAX_FILES) {
                            // Each copy of the row is charged before it is made.
                            let kind = pair.content_type.as_ref().map_or(0, String::len);
                            if fields.len() >= MAX_ROWS
                                || !report.charge(pair.key.len() + path.len() + kind)
                            {
                                break;
                            }
                            let value = FieldValue::File(path.to_owned());
                            fields.push(BodyField {
                                name: pair.key.clone(),
                                value,
                                content_type: pair.content_type.clone(),
                                enabled: pair.enabled,
                            });
                        }
                    }
                    None => {
                        let value = FieldValue::Text(pair.value.clone());
                        fields.push(field(pair, value));
                    }
                }
            }
            Body::Multipart(fields)
        }
        "file" => {
            let chosen = dictionary(blocks, "body:file")
                .into_iter()
                .find(|p| p.enabled);
            match chosen.as_ref().and_then(|p| file_path(&p.value)) {
                Some(path) => Body::File {
                    file: path.to_owned(),
                    content_type: chosen
                        .as_ref()
                        .and_then(|p| p.content_type.as_deref())
                        .map(|kind| limits::take(kind, MAX_FIELD, at, "content type", report))
                        .filter(|kind| !kind.is_empty()),
                },
                None => {
                    report.add(at, "a file body without its file");
                    Body::None
                }
            }
        }
        _ => {
            report.add(at, "a body of another kind");
            Body::None
        }
    }
}
