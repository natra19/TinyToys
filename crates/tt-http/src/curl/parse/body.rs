//! From the options to the request: URL, headers, auth and body.

use super::auth::auth;
use super::options::{Command, Data};
use super::{LeftOut, ParseError};
use crate::mask::{form_encode, is_unreserved, percent};
use crate::model::{
    Body, BodyField, FORMAT, FieldValue, HttpVersion, Request, RequestSettings, Row, TextBody,
};

const FORM_TYPE: &str = "application/x-www-form-urlencoded";

/// `--data-urlencode`: `content`, `=content` or `name=content`. The forms that read a file
/// return its name.
pub(super) fn urlencode(value: &str) -> Result<String, String> {
    let encode = |text: &str| percent(text, |b| !is_unreserved(b)).replace("%20", "+");
    let at = value.find(['=', '@']);
    match at {
        Some(at) if value.as_bytes()[at] == b'@' => Err(value[at + 1..].to_owned()),
        Some(0) => Ok(encode(&value[1..])),
        Some(at) => Ok(format!("{}={}", &value[..at], encode(&value[at + 1..]))),
        None => Ok(encode(value)),
    }
}

pub(super) fn build(
    mut command: Command,
    left_out: &mut Vec<LeftOut>,
) -> Result<Request, ParseError> {
    let mut url = command.url.take().ok_or(ParseError::NoUrl)?;
    let user_info = take_user_info(&mut url);
    let (mut headers, mut skip_headers) = headers(&command, left_out);
    let has_data = !command.data.is_empty();
    let body = if command.get {
        append_query(&mut url, &query_data(&command.data, left_out));
        Body::None
    } else if !command.form.is_empty() {
        if has_data {
            left_out.push(LeftOut::Other("Data given together with a form"));
        }
        Body::Multipart(
            command
                .form
                .iter()
                .filter_map(|f| field(f, left_out))
                .collect(),
        )
    } else if has_data {
        data_body(&command, &mut headers, &skip_headers, left_out)
    } else {
        Body::None
    };
    for piece in &command.url_query {
        append_query(&mut url, piece);
    }
    if command.json && !has_row(&headers, "Accept") {
        headers.push(row("Accept", "application/json"));
    }
    if matches!(body, Body::Multipart(_)) {
        // The boundary of the copied header does not fit the body that is made here.
        headers.retain(|row| !row.name.eq_ignore_ascii_case("content-type"));
    }
    let method = command.method.take().unwrap_or_else(|| {
        let implied = if command.head {
            "HEAD"
        } else if body != Body::None {
            "POST"
        } else {
            "GET"
        };
        implied.to_owned()
    });
    skip_headers.dedup();
    Ok(Request {
        format: FORMAT,
        name: String::new(),
        method,
        url,
        description: String::new(),
        skip_headers,
        params: Vec::new(),
        auth: auth(&command, user_info, &mut headers, left_out),
        headers,
        body,
        settings: RequestSettings {
            timeout_ms: None,
            follow_redirects: command.follow.then_some(true),
            http_version: if command.http11 {
                HttpVersion::Http11
            } else {
                HttpVersion::Automatic
            },
        },
        captures: Vec::new(),
    })
}

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

fn has_row(rows: &[Row], name: &str) -> bool {
    rows.iter().any(|row| row.name.eq_ignore_ascii_case(name))
}

/// The rows, and the names that `-H "Name:"` switches off.
fn headers(command: &Command, left_out: &mut Vec<LeftOut>) -> (Vec<Row>, Vec<String>) {
    let mut rows = Vec::new();
    let mut skip = Vec::new();
    for header in &command.headers {
        match header.split_once(':') {
            Some((name, value)) if !name.is_empty() => {
                let value = value.trim_matches([' ', '\t']);
                if value.is_empty() {
                    skip.push(name.trim().to_owned());
                } else {
                    rows.push(row(name.trim(), value));
                }
            }
            // HTTP/2 pseudo-headers of a browser.
            Some(_) => left_out.push(LeftOut::Other("A pseudo-header")),
            None => match header.strip_suffix(';') {
                Some(name) => rows.push(row(name.trim(), "")),
                None => left_out.push(LeftOut::Other("A header without a colon")),
            },
        }
    }
    match command.user_agent.as_deref() {
        Some("") => skip.push("User-Agent".to_owned()),
        Some(agent) if !has_row(&rows, "User-Agent") => rows.push(row("User-Agent", agent)),
        _ => {}
    }
    if let Some(referer) = &command.referer {
        let referer = referer.strip_suffix(";auto").unwrap_or(referer);
        if !referer.is_empty() && !has_row(&rows, "Referer") {
            rows.push(row("Referer", referer));
        }
    }
    if !command.cookies.is_empty() && !has_row(&rows, "Cookie") {
        rows.push(row("Cookie", &command.cookies.join("; ")));
    }
    (rows, skip)
}

/// `user:password@` of the URL, percent-decoded; the URL is left without it.
fn take_user_info(url: &mut String) -> Option<String> {
    let start = url.find("://").map_or(0, |at| at + 3);
    let end = url[start..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| start + at);
    let at = start + url[start..end].rfind('@')?;
    let info = decode(&url[start..at], false);
    url.replace_range(start..=at, "");
    Some(info)
}

fn decode(text: &str, plus_is_space: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|hex| bytes[at] == b'%' && hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(if plus_is_space && bytes[at] == b'+' {
                    b' '
                } else {
                    bytes[at]
                });
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn append_query(url: &mut String, piece: &str) {
    if piece.is_empty() {
        return;
    }
    let fragment = url.find('#').map(|at| url.split_off(at));
    if !url.contains('?') {
        url.push('?');
    } else if !url.ends_with(['?', '&']) {
        url.push('&');
    }
    url.push_str(piece);
    url.extend(fragment);
}

/// The data as one text; files are left out.
fn query_data(data: &[Data], left_out: &mut Vec<LeftOut>) -> String {
    let texts: Vec<&str> = data
        .iter()
        .filter_map(|piece| match piece {
            Data::Text(text) => Some(text.as_str()),
            Data::File(file) => {
                left_out.push(LeftOut::File(file.clone()));
                None
            }
        })
        .collect();
    texts.join("&")
}

fn data_body(
    command: &Command,
    headers: &mut Vec<Row>,
    skip: &[String],
    left_out: &mut Vec<LeftOut>,
) -> Body {
    let typed = headers
        .iter()
        .position(|row| row.name.eq_ignore_ascii_case("content-type"))
        .map(|at| headers.remove(at).value);
    let skipped = skip.iter().any(|n| n.eq_ignore_ascii_case("content-type"));
    if let [Data::File(file)] = command.data.as_slice() {
        left_out.push(LeftOut::File(file.clone()));
        let fallback = if command.json {
            "application/json"
        } else {
            FORM_TYPE
        };
        return Body::File {
            file: file.clone(),
            content_type: typed.or_else(|| (!skipped).then(|| fallback.to_owned())),
        };
    }
    // `--json` pieces are joined as they are.
    let text = if command.json {
        let texts = command.data.iter().filter_map(|piece| match piece {
            Data::Text(text) => Some(text.as_str()),
            Data::File(file) => {
                left_out.push(LeftOut::File(file.clone()));
                None
            }
        });
        texts.collect()
    } else {
        query_data(&command.data, left_out)
    };
    let default = if command.json {
        "application/json"
    } else {
        FORM_TYPE
    };
    let content_type = typed.unwrap_or_else(|| default.to_owned());
    if !skipped
        && content_type.eq_ignore_ascii_case(FORM_TYPE)
        && let Some(fields) = form_fields(&text)
    {
        return Body::Form(fields);
    }
    typed_text(text, content_type, skipped)
}

fn typed_text(text: String, content_type: String, skipped: bool) -> Body {
    let lower = content_type.to_ascii_lowercase();
    let (kind, default): (fn(TextBody) -> Body, &str) = if lower.contains("json") {
        (Body::Json, "application/json")
    } else if lower.contains("xml") {
        (Body::Xml, "application/xml")
    } else {
        (Body::Text, "text/plain")
    };
    let is_default = skipped || content_type == default;
    kind(TextBody {
        text,
        content_type: (!is_default).then_some(content_type),
    })
}

/// Only if the rows would be encoded back to exactly this text.
fn form_fields(text: &str) -> Option<Vec<BodyField>> {
    text.split('&')
        .map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let (plain_name, plain_value) = (decode(name, true), decode(value, true));
            let same = form_encode(&plain_name) == name && form_encode(&plain_value) == value;
            (same && !(name.is_empty() && value.is_empty())).then_some(BodyField {
                name: plain_name,
                value: FieldValue::Text(plain_value),
                content_type: None,
                enabled: true,
            })
        })
        .collect()
}

/// `-F` and `--form-string`.
fn field((literal, text): &(bool, String), left_out: &mut Vec<LeftOut>) -> Option<BodyField> {
    let Some((name, content)) = text.split_once('=') else {
        left_out.push(LeftOut::Other("A form field without ="));
        return None;
    };
    let field = |value, content_type| BodyField {
        name: name.to_owned(),
        value,
        content_type,
        enabled: true,
    };
    if *literal {
        return Some(field(FieldValue::Text(content.to_owned()), None));
    }
    if let Some(file) = content.strip_prefix('<') {
        left_out.push(LeftOut::File(form_word(file).0));
        return None;
    }
    let (file, content) = match content.strip_prefix('@') {
        Some(rest) => (true, rest),
        None => (false, content),
    };
    let (value, mut rest) = form_word(content);
    if file && rest.starts_with(',') {
        left_out.push(LeftOut::Other("All but the first file of a form field"));
        rest = rest.find(';').map_or("", |at| &rest[at..]);
    }
    let content_type = form_parameters(rest, left_out);
    if file {
        left_out.push(LeftOut::File(value.clone()));
        Some(field(FieldValue::File(value), content_type))
    } else {
        Some(field(FieldValue::Text(value), content_type))
    }
}

/// A quoted word with `\\` and `\"`, or the text up to `;` or `,`; and what follows it.
fn form_word(text: &str) -> (String, &str) {
    let Some(quoted) = text.strip_prefix('"') else {
        let end = text.find([';', ',']).unwrap_or(text.len());
        return (text[..end].to_owned(), &text[end..]);
    };
    let mut word = String::new();
    let mut chars = quoted.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (word, &quoted[at + 1..]),
            '\\' if chars.peek().is_some_and(|(_, c)| matches!(c, '"' | '\\')) => {
                word.extend(chars.next().map(|(_, c)| c));
            }
            other => word.push(other),
        }
    }
    // Not closed: curl takes it as written.
    (text.to_owned(), "")
}

/// `;type=…` is brought over, a `charset` after it belongs to it.
fn form_parameters(rest: &str, left_out: &mut Vec<LeftOut>) -> Option<String> {
    let mut content_type: Option<String> = None;
    for parameter in rest.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(kind) = parameter.strip_prefix("type=") {
            content_type = Some(kind.to_owned());
        } else if let Some(kind) = &mut content_type
            && parameter.starts_with("charset=")
        {
            kind.push_str("; ");
            kind.push_str(parameter);
        } else {
            left_out.push(LeftOut::Other(
                "A file name or extra headers of a form field",
            ));
        }
    }
    content_type
}
