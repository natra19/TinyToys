//! From the assembled request to the arguments of curl.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::text::{Argument, text};
use super::{Curl, Options, Warning, WriteError, hide, http11};
use crate::assemble::{DeferredAuth, Header, HeaderSource, Input, Part, PartValue, Wire, WireBody};
use crate::mask::Marked;

const FORM_TYPE: &str = "application/x-www-form-urlencoded";

struct Line<'a> {
    options: &'a Options<'a>,
    /// Each entry is one line of the command: an option and its value. The URL has no option.
    arguments: Vec<Argument>,
    has_secret: bool,
    warnings: Vec<Warning>,
}

impl Line<'_> {
    fn flag(&mut self, flag: &'static str) {
        self.arguments.push((flag, None));
    }

    fn option(&mut self, flag: &'static str, value: &str, part: &'static str) {
        self.arguments.push((flag, Some((value.to_owned(), part))));
    }

    /// The text to write for a part that may hold secrets.
    fn text(&mut self, text: &Marked) -> String {
        if self.options.include_secrets {
            self.has_secret |= text.has_secret();
            text.expose().to_owned()
        } else {
            hide::marked(text)
        }
    }
}

pub(super) fn render(input: &Input, wire: &Wire, options: &Options) -> Result<Curl, WriteError> {
    let mut line = Line {
        options,
        arguments: Vec::new(),
        has_secret: options.include_secrets && !wire.used_secrets.is_empty(),
        warnings: Vec::new(),
    };
    // a captured value is written as any variable, and is as private as a secret
    if !wire.tracked.is_empty() {
        line.has_secret = true;
        line.warnings.push(Warning::CapturedValues);
    }
    if !wire.missing.is_empty() {
        line.warnings.push(Warning::Missing(wire.missing.clone()));
    }
    url(&mut line, wire)?;
    method(&mut line, wire)?;
    headers(&mut line, input, wire)?;
    auth(&mut line, wire)?;
    body(&mut line, &wire.body)?;
    settings(&mut line, input);
    finish(line)
}

fn url(line: &mut Line, wire: &Wire) -> Result<(), WriteError> {
    let mut url = line.text(&wire.url.full());
    if !line.options.include_secrets {
        url = hide::names(&url);
    }
    // curl would read brackets and braces as a pattern for many URLs.
    if url.contains(['[', ']', '{', '}']) {
        line.flag("-g");
    }
    // The URL goes on the first line, after `curl`.
    line.arguments.insert(0, ("", Some((url, "URL"))));
    Ok(())
}

fn method(line: &mut Line, wire: &Wire) -> Result<(), WriteError> {
    let implied = if wire.body == WireBody::None {
        "GET"
    } else {
        "POST"
    };
    if wire.method == "HEAD" && wire.body == WireBody::None {
        line.flag("--head");
    } else if wire.method != implied {
        line.option("-X", &wire.method, "method");
    }
    Ok(())
}

/// The user name and password of a made `Basic` header, which `-u` shows readably.
fn basic(header: &Header) -> Option<(String, String)> {
    if header.source != HeaderSource::Auth || !header.is("Authorization") {
        return None;
    }
    let encoded = header.value.expose().strip_prefix("Basic ")?;
    let pair = String::from_utf8(STANDARD.decode(encoded).ok()?).ok()?;
    let (user, password) = pair.split_once(':')?;
    Some((user.to_owned(), password.to_owned()))
}

fn headers(line: &mut Line, input: &Input, wire: &Wire) -> Result<(), WriteError> {
    for header in &wire.headers {
        if let Some((user, password)) = basic(header) {
            let password = if line.options.include_secrets {
                line.has_secret = true;
                password
            } else {
                hide::value(&password)
            };
            line.option("-u", &format!("{user}:{password}"), "user name or password");
            continue;
        }
        if header.source == HeaderSource::Auto {
            if header.is("User-Agent") {
                continue;
            }
            if header.is("Accept-Encoding") {
                line.flag("--compressed");
                continue;
            }
            // curl makes these itself.
            let multipart = matches!(wire.body, WireBody::Multipart(_));
            let form = wire.body != WireBody::None && header.value.expose() == FORM_TYPE;
            if header.is("Content-Type") && (multipart || form) {
                continue;
            }
        }
        let api_key = wire
            .api_key_header
            .as_ref()
            .is_some_and(|name| header.is(name.expose()));
        let value = if api_key && !line.options.include_secrets {
            hide::value(header.value.expose())
        } else {
            line.has_secret |= api_key;
            line.text(&header.value)
        };
        let name = line.text(&header.name);
        // `Name:` would remove the header; `Name;` sends it empty.
        let text = if value.trim().is_empty() {
            format!("{name};")
        } else {
            format!("{name}: {value}")
        };
        line.option("-H", &text, "header");
    }
    // Switched off here, but curl would add its own.
    let sends_data = matches!(wire.body, WireBody::Text(_) | WireBody::File { .. });
    for (name, added) in [("Content-Type", sends_data), ("User-Agent", true)] {
        let skipped = input
            .request
            .skip_headers
            .iter()
            .any(|skip| skip.eq_ignore_ascii_case(name));
        if added && skipped && !wire.has_header(name) {
            line.option("-H", &format!("{name}:"), "header");
        }
    }
    Ok(())
}

fn auth(line: &mut Line, wire: &Wire) -> Result<(), WriteError> {
    line.has_secret |= line.options.include_secrets && hide::is_secret_auth(wire.deferred.as_ref());
    match &wire.deferred {
        None => Ok(()),
        Some(DeferredAuth::ClientCert) => {
            line.warnings.push(Warning::ClientCertificate);
            Ok(())
        }
        Some(DeferredAuth::OAuth2(_)) => {
            // a typed header wins and is written with the others
            if wire.has_header("Authorization") {
                return Ok(());
            }
            let token = match line.options.oauth_token {
                _ if !line.options.include_secrets => Some(hide::PLACEHOLDER),
                token => token,
            };
            match token {
                Some(token) => {
                    line.has_secret |= line.options.include_secrets;
                    let header = format!("Authorization: Bearer {token}");
                    line.option("-H", &header, "token");
                }
                None => line.warnings.push(Warning::NoOAuthToken),
            }
            Ok(())
        }
        Some(DeferredAuth::Digest {
            user_name,
            password,
        }) => {
            let user = line.text(user_name);
            if user.contains(':') {
                return Err(WriteError::Curl("colon in the user name"));
            }
            let pair = format!("{user}:{}", line.text(password));
            line.flag("--digest");
            line.option("-u", &pair, "user name or password");
            Ok(())
        }
        Some(DeferredAuth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        }) => {
            let (region, service) = (line.text(region), line.text(service));
            let key = line.text(access_key);
            // The access key goes into the `Authorization` header that curl makes.
            if key.contains(['\r', '\n']) {
                return Err(WriteError::Curl("line break in the AWS access key"));
            }
            if [&region, &service, &key].iter().any(|t| t.contains(':')) {
                return Err(WriteError::Curl("colon in an AWS field"));
            }
            let scope = format!("aws:amz:{region}:{service}");
            line.option("--aws-sigv4", scope.trim_end_matches(':'), "region");
            let pair = format!("{key}:{}", line.text(secret_key));
            line.option("-u", &pair, "AWS key");
            if !session_token.is_empty() {
                let header = format!("x-amz-security-token: {}", line.text(session_token));
                line.option("-H", &header, "session token");
            }
            Ok(())
        }
    }
}

fn body(line: &mut Line, body: &WireBody) -> Result<(), WriteError> {
    match body {
        WireBody::None => Ok(()),
        WireBody::Text(text) => {
            let mut text = line.text(text);
            if !line.options.include_secrets {
                text = hide::names(&text);
            }
            // `--data-raw` gives `@` no meaning.
            line.option("--data-raw", &text, "body");
            Ok(())
        }
        WireBody::Multipart(parts) => parts.iter().try_for_each(|p| part(line, p)),
        WireBody::File { path } => {
            let path = file_path(line, path)?;
            line.option("--data-binary", &format!("@{path}"), "file path");
            Ok(())
        }
    }
}

fn file_path(line: &mut Line, path: &Marked) -> Result<String, WriteError> {
    let path = line.text(path);
    if path.is_empty() || path == "-" {
        return Err(WriteError::Curl("file path"));
    }
    if !std::path::Path::new(&path).is_absolute() && !path.starts_with('/') {
        line.warnings.push(Warning::RelativeFile(path.clone()));
    }
    Ok(path)
}

/// A quoted word of `-F`, where `\` and `"` are escaped.
fn form_word(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

/// A type that cannot add `;headers=@file` or another parameter to `-F`.
fn form_type(text: &str) -> Result<&str, WriteError> {
    let plain = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-/".contains(&b))
    };
    let (kind, charset) = match text.split_once(';') {
        Some((kind, rest)) => (kind, rest.trim().strip_prefix("charset=")),
        None => (text, Some("utf-8")),
    };
    if plain(kind) && charset.is_some_and(plain) {
        Ok(text)
    } else {
        Err(WriteError::Curl("content type of a form field"))
    }
}

fn part(line: &mut Line, part: &Part) -> Result<(), WriteError> {
    let name = line.text(&part.name);
    // curl splits the argument at the first `=`.
    if name.contains('=') {
        return Err(WriteError::Curl("`=` in a form field name"));
    }
    let content_type = part.content_type.as_ref().map(|kind| line.text(kind));
    let suffix = match content_type.as_deref() {
        Some(kind) if !kind.is_empty() => format!(";type={}", form_type(kind)?),
        _ => String::new(),
    };
    match &part.value {
        PartValue::Text(value) if suffix.is_empty() => {
            let pair = format!("{name}={}", line.text(value));
            line.option("--form-string", &pair, "form field");
            Ok(())
        }
        PartValue::Text(value) => {
            let pair = format!("{name}={}{suffix}", form_word(&line.text(value)));
            line.option("-F", &pair, "form field");
            Ok(())
        }
        PartValue::File(path) => {
            let path = file_path(line, path)?;
            let pair = format!("{name}=@{}{suffix}", form_word(&path));
            line.option("-F", &pair, "form field");
            Ok(())
        }
    }
}

fn settings(line: &mut Line, input: &Input) {
    if http11(input) {
        line.flag("--http1.1");
    }
    if line.options.insecure {
        line.flag("-k");
    }
    if line.options.follow_redirects {
        // curl keeps custom headers across hosts; TinyToys does not.
        if line.has_secret {
            line.warnings.push(Warning::RedirectsOff);
        } else {
            line.flag("-L");
        }
    }
}

/// curl gives an escaped line break back, so in a header, or in a part of the scope of a
/// signature, it would add header lines of its own.
fn one_line(arguments: &[Argument]) -> Result<(), WriteError> {
    let broken = arguments.iter().any(|(flag, value)| {
        matches!(*flag, "-H" | "--aws-sigv4" | "-X")
            && value
                .as_ref()
                .is_some_and(|(value, _)| value.contains(['\r', '\n']))
    });
    if broken {
        Err(WriteError::Curl("line break in a header or token"))
    } else {
        Ok(())
    }
}

fn finish(line: Line) -> Result<Curl, WriteError> {
    one_line(&line.arguments)?;
    Ok(Curl {
        text: text(&line.arguments, line.options.shell)?,
        has_secret: line.has_secret,
        warnings: line.warnings,
    })
}
