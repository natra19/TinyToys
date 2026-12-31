//! One operation: parameters, body and security.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::super::bundle::empty_request;
use super::super::limits::{self, MAX_FIELD, MAX_NAME, MAX_URL, Part, is_variable_name};
use super::super::read::{flag, list, scalar, size_within, text_at};
use super::super::report::{Report, word};
use super::schema::NODES_PER_FILE;
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, ClientAuthentication, FieldValue, OAuth2, OAuthGrant,
    Request, Row, SecretValue, TextBody,
};

/// References followed one after another; a cycle ends here.
const MAX_HOPS: usize = 32;
/// Parameters and properties of one operation.
const MAX_PARAMETERS: usize = 500;
/// One example of the file that becomes a body.
const MAX_BODY: usize = 1024 * 1024;
/// A `$ref` is a short pointer; a long one repeated would be looked up again and again.
const MAX_REFERENCE: usize = 1_000;

pub(super) struct Context<'a> {
    root: &'a Value,
    /// Schema visits left for examples.
    pub(super) nodes: usize,
}

fn variable(name: &str) -> String {
    format!("{{{{{name}}}}}")
}

impl<'a> Context<'a> {
    pub(super) fn new(root: &'a Value) -> Self {
        Self {
            root,
            nodes: NODES_PER_FILE,
        }
    }

    /// The target of a `$ref` chain inside the file; the value itself where it is none.
    pub(super) fn deref(&self, value: &'a Value, at: &str, report: &mut Report) -> &'a Value {
        let mut current = value;
        for _ in 0..MAX_HOPS {
            let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
                return current;
            };
            if reference.len() > MAX_REFERENCE {
                report.add(at, "a very long reference");
                return &Value::Null;
            }
            let Some(pointer) = reference.strip_prefix('#') else {
                report.add(at, "a reference to another file or address");
                return &Value::Null;
            };
            match self.root.pointer(pointer) {
                Some(target) => current = target,
                None => {
                    report.add(at, "a reference to something that is not there");
                    return &Value::Null;
                }
            }
        }
        report.add(at, "references that go in a circle");
        &Value::Null
    }

    /// The first scheme of the first requirement; `Inherit` without `security`.
    pub(super) fn auth(&self, security: Option<&'a Value>, at: &str, report: &mut Report) -> Auth {
        let Some(requirements) = security.and_then(Value::as_array) else {
            return Auth::Inherit;
        };
        let first = requirements.first().and_then(Value::as_object);
        let Some((name, scopes)) = first.and_then(|r| r.iter().next()) else {
            return Auth::None;
        };
        if requirements.len() > 1 || first.is_some_and(|r| r.len() > 1) {
            report.add(at, "other or combined security schemes");
        }
        let scheme = self
            .root
            .pointer("/components/securitySchemes")
            .and_then(|schemes| schemes.get(name))
            .map(|scheme| self.deref(scheme, at, report));
        let Some(scheme) = scheme else {
            report.add(at, "an unknown security scheme");
            return Auth::None;
        };
        let template = |name: &str| SecretValue::Template(variable(name));
        match text_at(scheme, "type") {
            "apiKey" => {
                let placement = match text_at(scheme, "in") {
                    "header" => ApiKeyPlacement::Header,
                    "query" => ApiKeyPlacement::Query,
                    _ => {
                        report.add(at, "an API key in a cookie");
                        return Auth::None;
                    }
                };
                Auth::ApiKey {
                    name: limits::take(
                        text_at(scheme, "name"),
                        MAX_FIELD,
                        at,
                        "auth field",
                        report,
                    ),
                    value: template("apiKey"),
                    placement,
                }
            }
            "http" => match word(text_at(scheme, "scheme"))
                .to_ascii_lowercase()
                .as_str()
            {
                "bearer" => Auth::Bearer {
                    token: template("token"),
                },
                "basic" => Auth::Basic {
                    user_name: variable("userName"),
                    password: template("password"),
                },
                "digest" => Auth::Digest {
                    user_name: variable("userName"),
                    password: template("password"),
                },
                other => {
                    report.add(at, format!("{} authentication", word(other)));
                    Auth::None
                }
            },
            "oauth2" => oauth2(scheme, scopes, at, report),
            other => {
                report.add(at, format!("{} authentication", word(other)));
                Auth::None
            }
        }
    }

    /// The text of a parameter's example or default; empty if there is none to use.
    fn parameter_value(&mut self, parameter: &'a Value) -> String {
        let schema = parameter.get("schema");
        let given = parameter
            .get("example")
            .or_else(|| schema.and_then(|s| s.get("example")))
            .or_else(|| schema.and_then(|s| s.get("default")));
        match given {
            Some(Value::String(text)) if text.len() <= 1_000 => text.clone(),
            Some(value @ (Value::Bool(_) | Value::Number(_))) => scalar(value),
            _ => String::new(),
        }
    }

    pub(super) fn request(
        &mut self,
        path: &str,
        method: &str,
        item: &'a Value,
        operation: &'a Value,
        report: &mut Report,
    ) -> Request {
        let name = [
            text_at(operation, "summary"),
            text_at(operation, "operationId"),
        ]
        .into_iter()
        .find(|t| !t.is_empty())
        .map_or_else(|| limits::join(&format!("{method} "), path), str::to_owned);
        let name = limits::short(&name);
        let mut request = empty_request(&name);
        request.method = method.to_owned();
        let description = text_at(operation, "description");
        request.description = limits::take(description, MAX_URL, &name, "description", report);

        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        let mut paths: HashMap<&str, String> = HashMap::new();
        let mut query = String::new();
        for value in list(operation, "parameters")
            .iter()
            .chain(list(item, "parameters"))
            .take(MAX_PARAMETERS)
        {
            let parameter = self.deref(value, &name, report);
            let (key, place) = (text_at(parameter, "name"), text_at(parameter, "in"));
            if key.len() > MAX_NAME || place.len() > MAX_NAME {
                report.add(&name, "a parameter with a very long name");
                continue;
            }
            // The operation's parameter replaces the path's.
            if !seen.insert((key, place)) {
                continue;
            }
            let required = flag(parameter, "required");
            let mut value = self.parameter_value(parameter);
            if value.is_empty() && is_variable_name(key) {
                value = variable(key);
            }
            if !report.charge(key.len() + value.len()) {
                break;
            }
            match place {
                "path" => {
                    paths.insert(key, limits::encode(&value, Part::Segment));
                }
                "query" if required => {
                    query.push(if query.is_empty() { '?' } else { '&' });
                    query.push_str(&limits::encode(key, Part::QueryName));
                    query.push('=');
                    query.push_str(&limits::encode(&value, Part::QueryValue));
                }
                "query" => request.params.push(Row {
                    name: key.to_owned(),
                    value,
                    enabled: false,
                }),
                "header" => {
                    let skipped = ["accept", "content-type", "authorization"]
                        .iter()
                        .any(|s| key.eq_ignore_ascii_case(s));
                    if !skipped {
                        request.headers.push(Row {
                            name: key.to_owned(),
                            value,
                            enabled: required,
                        });
                    }
                }
                "" => {}
                other => report.add(&name, format!("a {} parameter", word(other))),
            }
        }
        request.url = url(path, &paths, &query, &name, report);
        if let Some(body) = operation.get("requestBody") {
            let body = self.deref(body, &name, report);
            request.body = self.body(body, &name, report);
        }
        if operation.get("security").is_some() {
            request.auth = self.auth(operation.get("security"), &name, report);
        }
        request
    }

    fn body(&mut self, body: &'a Value, at: &str, report: &mut Report) -> Body {
        let Some(content) = body.get("content").and_then(Value::as_object) else {
            return Body::None;
        };
        let preferred = content
            .iter()
            .find(|(kind, _)| kind.contains("json"))
            .or_else(|| content.iter().next());
        let Some((kind, media)) = preferred else {
            return Body::None;
        };
        let empty = &Value::Null;
        let schema = media.get("schema").unwrap_or(empty);
        let given = media.get("example").or_else(|| {
            let first = media.get("examples")?.as_object()?.values().next()?;
            self.deref(first, at, report).get("value")
        });
        let example = match given {
            Some(given) => {
                // Measured and charged before it is copied: references repeat it.
                let size = size_within(given, MAX_BODY);
                if !report.charge(size.unwrap_or(MAX_BODY)) {
                    return Body::None;
                }
                if size.is_none() {
                    report.add(at, "a very large example body");
                    return Body::None;
                }
                given.clone()
            }
            None => self.example(schema, at, report),
        };
        let form = |file_names: bool| -> Vec<BodyField> {
            let object = example.as_object();
            object
                .into_iter()
                .flatten()
                .take(MAX_PARAMETERS)
                .filter(|(name, _)| name.len() <= MAX_NAME)
                .map(|(name, value)| {
                    let binary = file_names
                        && schema
                            .get("properties")
                            .and_then(|p| p.get(name)?.get("format"))
                            .and_then(Value::as_str)
                            == Some("binary");
                    BodyField {
                        name: name.clone(),
                        value: if binary {
                            FieldValue::File(String::new())
                        } else if value.is_object() || value.is_array() {
                            FieldValue::Text(value.to_string())
                        } else {
                            FieldValue::Text(scalar(value))
                        },
                        content_type: None,
                        enabled: true,
                    }
                })
                .collect()
        };
        let essence = kind.split(';').next().unwrap_or_default().trim();
        if essence.len() > MAX_NAME {
            report.add(at, "a very long content type");
            return Body::None;
        }
        let pretty = || match &example {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => serde_json::to_string_pretty(other).unwrap_or_default(),
        };
        // Charged as it will be written: indentation makes a deep example many times larger.
        let written = if matches!(
            essence,
            "application/x-www-form-urlencoded" | "multipart/form-data"
        ) {
            size_within(&example, MAX_BODY).unwrap_or(MAX_BODY)
        } else {
            pretty_length(&example)
        };
        if !report.charge(written) {
            return Body::None;
        }
        match essence {
            "application/x-www-form-urlencoded" => Body::Form(form(false)),
            "multipart/form-data" => Body::Multipart(form(true)),
            _ => {
                let text = pretty();
                let typed = |default: &str| TextBody {
                    text: text.clone(),
                    content_type: (essence != default && !essence.contains('*'))
                        .then(|| essence.to_owned()),
                };
                if essence.ends_with("json") {
                    Body::Json(typed("application/json"))
                } else if essence.ends_with("xml") {
                    Body::Xml(typed("application/xml"))
                } else {
                    Body::Text(typed("text/plain"))
                }
            }
        }
    }
}

fn oauth2(scheme: &Value, scopes: &Value, at: &str, report: &mut Report) -> Auth {
    let flows = scheme.get("flows");
    let flow = |name: &str| flows.and_then(|f| f.get(name));
    let (grant, chosen) = if let Some(flow) = flow("authorizationCode") {
        (OAuthGrant::AuthorizationCode, flow)
    } else if let Some(flow) = flow("clientCredentials") {
        (OAuthGrant::ClientCredentials, flow)
    } else {
        report.add(at, "an OAuth 2 flow TinyToys does not have");
        return Auth::None;
    };
    let mut scope: Vec<&str> = Vec::new();
    let mut length = 0;
    for name in scopes.as_array().into_iter().flatten().take(MAX_PARAMETERS) {
        let name = name.as_str().unwrap_or_default();
        length += name.len() + 1;
        if length > MAX_FIELD {
            report.add(at, "very long OAuth 2 scopes");
            break;
        }
        scope.push(name);
    }
    let scope = scope.join(" ");
    Auth::OAuth2(OAuth2 {
        grant,
        authorization_url: limits::take(
            text_at(chosen, "authorizationUrl"),
            MAX_FIELD,
            at,
            "auth field",
            report,
        ),
        token_url: limits::take(
            text_at(chosen, "tokenUrl"),
            MAX_FIELD,
            at,
            "auth field",
            report,
        ),
        client_id: variable("clientId"),
        client_secret: SecretValue::Template(variable("clientSecret")),
        scope,
        client_authentication: ClientAuthentication::BasicHeader,
        redirect_port: None,
    })
}

/// `{{baseUrl}}` and the path: `{name}` takes the parameter's value, in one pass over the path.
fn url(
    path: &str,
    values: &HashMap<&str, String>,
    query: &str,
    at: &str,
    report: &mut Report,
) -> String {
    let mut url = "{{baseUrl}}".to_owned();
    // Without the slash the path would continue the host of the base URL.
    if !path.starts_with('/') {
        report.add(at, "a path without a leading /: one is added");
        url.push('/');
    }
    let literal = |text: &str, url: &mut String| {
        let parts: Vec<String> = text
            .split('/')
            .map(|part| limits::encode(&part.replace('{', "%7B"), Part::Segment))
            .collect();
        // Percent signs of the path are the author's own encoding.
        url.push_str(&parts.join("/").replace("%25", "%"));
    };
    let mut rest = path;
    while url.len() <= MAX_URL {
        let found = rest
            .split_once('{')
            .and_then(|(before, after)| Some((before, after.split_once('}')?)));
        let Some((before, (name, after))) = found else {
            break;
        };
        literal(before, &mut url);
        match values.get(name) {
            Some(value) => url.push_str(value),
            None if is_variable_name(name) => url.push_str(&variable(name)),
            None => {
                report.add(at, "a path parameter whose name is no variable name");
                literal(name, &mut url);
            }
        }
        rest = after;
    }
    literal(rest, &mut url);
    url.push_str(query);
    if url.len() > MAX_URL || !report.charge(url.len()) {
        report.add(at, "a very long URL");
        return String::new();
    }
    url
}

/// The length of the pretty text of a value, without building it.
fn pretty_length(value: &Value) -> usize {
    struct Length(usize);
    impl std::io::Write for Length {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    match value {
        Value::String(text) => text.len(),
        Value::Null => 0,
        other => {
            let mut length = Length(0);
            // Writing a `Value` into a counter does not fail.
            let _ = serde_json::to_writer_pretty(&mut length, other);
            length.0
        }
    }
}
