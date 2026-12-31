//! The body of a request of a `.http` file, up to the next `###`.

use super::super::bundle::Bundle;
use super::super::limits::{MAX_FIELD, MAX_ROWS};
use crate::model::{Auth, Body, BodyField, FieldValue, Request, SecretValue, TextBody};
use crate::vars;

/// `Basic user password` and `Basic user:password`, as both tools allow, and `Digest`.
pub(super) fn short_auth(request: &mut Request) {
    let Some(at) = request
        .headers
        .iter()
        .position(|h| h.name.eq_ignore_ascii_case("authorization"))
    else {
        return;
    };
    let words: Vec<&str> = request.headers[at].value.split_whitespace().collect();
    let (scheme, user, password) = match words[..] {
        [scheme, user, password] => (scheme, user, password),
        [scheme, pair] if pair.contains(':') => {
            let (user, password) = pair.split_once(':').unwrap_or((pair, ""));
            (scheme, user, password)
        }
        _ => return,
    };
    let password = SecretValue::Template(password.to_owned());
    let user_name = user.to_owned();
    request.auth = if scheme.eq_ignore_ascii_case("basic") {
        Auth::Basic {
            user_name,
            password,
        }
    } else if scheme.eq_ignore_ascii_case("digest") {
        Auth::Digest {
            user_name,
            password,
        }
    } else {
        return;
    };
    request.headers.remove(at);
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

fn drop_header(request: &mut Request, name: &str) {
    request
        .headers
        .retain(|h| !h.name.eq_ignore_ascii_case(name));
}

/// The body lines without response handlers and references to earlier responses.
fn text_of<'a>(lines: &[&'a str], at: &str, bundle: &mut Bundle) -> Vec<&'a str> {
    let mut kept = Vec::new();
    let mut handler = false;
    for &line in lines {
        let trimmed = line.trim();
        if handler {
            handler = !trimmed.ends_with("%}");
        } else if let Some(rest) = trimmed
            .strip_prefix("> ")
            .or_else(|| trimmed.starts_with(">{%").then(|| &trimmed[1..]))
        {
            bundle.report.script(at, "response handler");
            handler = rest.trim_start().starts_with("{%") && !rest.ends_with("%}");
        } else if trimmed.starts_with(">> ") || trimmed.starts_with(">>! ") {
            bundle.report.add(at, "saving the response to a file");
        } else if trimmed.starts_with("<> ") {
            bundle.report.add(at, "a link to an earlier response");
        } else {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    kept
}

/// The path of a `< file` or `<@ file` line.
fn file_line(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('<')?;
    let rest = match rest.strip_prefix('@') {
        Some(rest) => rest.split_once([' ', '\t']).map_or("", |(_, path)| path),
        None => rest.strip_prefix([' ', '\t'])?,
    };
    let path = rest.trim();
    Some(path.strip_prefix("./").unwrap_or(path)).filter(|p| !p.is_empty())
}

pub(super) fn read(request: &mut Request, lines: &[&str], graphql: bool, bundle: &mut Bundle) {
    let at = request.name.clone();
    let lines = text_of(lines, &at, bundle);
    let marked_graphql =
        header(request, "x-request-type").is_some_and(|v| v.eq_ignore_ascii_case("graphql"));
    let answers = request
        .headers
        .iter()
        .map(|h| h.value.as_str())
        .chain(lines.iter().copied())
        .chain([request.url.as_str()])
        .flat_map(vars::references)
        .any(|r| r.name.contains(".response.") || r.name.contains(".request."));
    // Such a name has characters a variable may not have, so it stays as text.
    let text_answers =
        lines.iter().any(|l| l.contains(".response.body")) || request.url.contains(".response.");
    if answers || text_answers {
        bundle
            .report
            .add(&at, "values taken from another request's answer");
    }
    if graphql || marked_graphql {
        drop_header(request, "x-request-type");
        let split = lines.iter().position(|l| l.trim().is_empty());
        let (query, rest) = lines.split_at(split.unwrap_or(lines.len()));
        request.body = Body::Graphql {
            query: query.join("\n"),
            variables: rest.join("\n").trim().to_owned(),
        };
        return;
    }
    if lines.is_empty() {
        return;
    }
    let content_type = header(request, "content-type").map(str::to_owned);
    let essence = content_type
        .as_deref()
        .and_then(|t| t.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if let [line] = lines[..]
        && let Some(path) = file_line(line)
    {
        drop_header(request, "content-type");
        request.body = Body::File {
            file: path.to_owned(),
            content_type,
        };
        return;
    }
    if essence == "multipart/form-data"
        && let Some(fields) = content_type
            .as_deref()
            .and_then(boundary)
            .and_then(|b| multipart(&lines, b, &at, bundle))
    {
        drop_header(request, "content-type");
        request.body = Body::Multipart(fields);
        return;
    }
    if essence == "application/x-www-form-urlencoded"
        && let Some(fields) = form(&lines)
    {
        drop_header(request, "content-type");
        request.body = Body::Form(fields);
        return;
    }
    if lines.iter().any(|l| file_line(l).is_some()) {
        bundle.report.add(&at, "a file inserted into a text body");
    }
    drop_header(request, "content-type");
    let text = lines.join("\n");
    let typed = |default: &str, text: String| TextBody {
        text,
        content_type: content_type.clone().filter(|t| t != default),
    };
    request.body = if essence.ends_with("json") {
        Body::Json(typed("application/json", text))
    } else if essence.ends_with("xml") {
        Body::Xml(typed("application/xml", text))
    } else {
        Body::Text(typed("text/plain", text))
    };
}

/// `a=1&b=2`, also over lines; `None` if it is something else.
pub(in super::super) fn form(lines: &[&str]) -> Option<Vec<BodyField>> {
    let text: String = lines.iter().map(|l| l.trim()).collect();
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .take(MAX_ROWS + 1)
        .map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some(BodyField {
                name: decode(name)?,
                value: FieldValue::Text(decode(value)?),
                content_type: None,
                enabled: true,
            })
        })
        .collect()
}

/// Form decoding; `None` where the bytes are not UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|h| bytes[at] == b'%' && h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn boundary(content_type: &str) -> Option<&str> {
    let (_, rest) = content_type.split_once("boundary=")?;
    let boundary = rest.split(';').next()?.trim().trim_matches('"');
    (!boundary.is_empty()).then_some(boundary)
}

/// A `name="…"` parameter of `Content-Disposition`.
fn parameter(line: &str, name: &str) -> Option<String> {
    line.split(';').find_map(|part| {
        let value = part.trim().strip_prefix(name)?.strip_prefix('=')?;
        Some(value.trim_matches('"').to_owned())
    })
}

fn multipart(
    lines: &[&str],
    boundary: &str,
    at: &str,
    bundle: &mut Bundle,
) -> Option<Vec<BodyField>> {
    let open = format!("--{boundary}");
    let close = format!("--{boundary}--");
    let mut fields = Vec::new();
    let mut parts = lines
        .split(|l| l.trim_end() == open || l.trim_end() == close)
        .skip(1)
        .peekable();
    parts.peek()?;
    for part in parts {
        if fields.len() >= MAX_ROWS {
            bundle.report.add(at, "more than 1,000 rows");
            break;
        }
        if part.is_empty() {
            continue;
        }
        let split = part.iter().position(|l| l.trim().is_empty())?;
        let (headers, content) = part.split_at(split);
        let content = &content[1..];
        let (mut name, mut content_type) = (None, None);
        for line in headers {
            let Some((header, value)) = line.split_once(':') else {
                continue;
            };
            if header.eq_ignore_ascii_case("content-disposition") {
                name = parameter(value, "name");
            } else if header.eq_ignore_ascii_case("content-type") {
                content_type = Some(value.trim().to_owned());
            } else {
                bundle.report.add(at, "a header of a multipart part");
            }
        }
        let file = match content {
            [line] => file_line(line),
            _ => None,
        };
        fields.push(BodyField {
            name: name.filter(|n: &String| n.len() <= MAX_FIELD)?,
            value: match file {
                Some(path) => FieldValue::File(path.to_owned()),
                None => FieldValue::Text(content.join("\n")),
            },
            content_type,
            enabled: true,
        });
    }
    Some(fields)
}
