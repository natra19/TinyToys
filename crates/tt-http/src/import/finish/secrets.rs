//! Literal credentials leave the files: Auth fields become secret references, credential headers
//! become Auth or secret variables, and credential query, form and variable values become secret
//! variables. Text of a raw body is kept as it was typed.

use std::collections::{HashMap, HashSet};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};

use super::super::Seed;
use super::super::bundle::{Bundle, Item, Secret};
use super::super::report::Report;
use crate::mask::is_credential_header;
use crate::model::{Auth, Body, FieldValue, Request, Row, SecretValue, Variable, VariableValue};
use crate::vars;

const FIELDS: [&str; 12] = [
    "token",
    "access_token",
    "refresh_token",
    "key",
    "api_key",
    "apikey",
    "secret",
    "client_secret",
    "password",
    "sig",
    "signature",
    "passwd",
];

/// Whether a text holds nothing that would be a secret: empty, or references, possibly behind
/// an authentication scheme.
fn harmless(value: &str) -> bool {
    let value = value.trim();
    let rest = match value.split_once(' ') {
        Some((scheme, rest))
            if ["bearer", "basic", "token"]
                .iter()
                .any(|known| scheme.eq_ignore_ascii_case(known)) =>
        {
            rest
        }
        _ => value,
    };
    rest.is_empty() || vars::only_references(rest)
}

fn sensitive_field(name: &str) -> bool {
    FIELDS.iter().any(|field| name.eq_ignore_ascii_case(field))
}

/// A variable whose name says it holds a credential. `tokenUrl` does not.
fn sensitive_variable(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "accesskey",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

/// New secret variables one import may make.
const MAX_MOVED: usize = 10_000;

struct Vault<'a> {
    report: &'a mut Report,
    seed: Seed,
    made: u64,
    /// Names no new variable may take.
    taken: HashSet<String>,
    /// New secret variables of the collection.
    variables: Vec<Secret>,
    /// Their names by value, and the last number tried for a name. A hostile file has many.
    by_value: HashMap<String, String>,
    numbers: HashMap<String, u32>,
    auth: Vec<Secret>,
}

impl Vault<'_> {
    /// The reference to a new secret variable holding `value`; the same value shares one.
    fn variable(&mut self, hint: &str, value: &str) -> String {
        if let Some(name) = self.by_value.get(value) {
            return format!("{{{{{name}}}}}");
        }
        if self.variables.len() >= MAX_MOVED {
            self.report
                .add("", "more than 10,000 credentials: the others have no value");
            return "{{secret}}".to_owned();
        }
        let stem: String = hint
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "_.-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .take(80)
            .collect::<String>()
            .to_ascii_lowercase();
        let mut name = stem.clone();
        let number = self.numbers.entry(stem.clone()).or_insert(1);
        while name.is_empty() || !self.taken.insert(name.clone()) {
            *number += 1;
            name = format!("{stem}-{number}");
        }
        self.by_value.insert(value.to_owned(), name.clone());
        self.variables.push(Secret {
            name: name.clone(),
            value: value.to_owned(),
        });
        format!("{{{{{name}}}}}")
    }

    fn key(&mut self) -> String {
        self.made += 1;
        let mut hash = Sha256::new();
        hash.update(self.seed);
        hash.update(self.made.to_le_bytes());
        hash.finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// A literal of an Auth field goes to the store; a template with a reference stays.
    fn field(&mut self, value: &mut SecretValue) {
        let SecretValue::Template(text) = value else {
            return;
        };
        if text.is_empty() || !vars::references(text).is_empty() {
            return;
        }
        let name = self.key();
        self.auth.push(Secret {
            name: name.clone(),
            value: std::mem::take(text),
        });
        *value = SecretValue::Stored(name);
    }

    fn auth(&mut self, auth: &mut Auth) {
        match auth {
            Auth::Inherit | Auth::None | Auth::ClientCert => {}
            Auth::Basic { password, .. } | Auth::Digest { password, .. } => self.field(password),
            Auth::Bearer { token } => self.field(token),
            Auth::ApiKey { value, .. } => self.field(value),
            Auth::OAuth2(oauth) => self.field(&mut oauth.client_secret),
            Auth::Aws {
                access_key,
                secret_key,
                session_token,
                ..
            } => {
                self.field(access_key);
                self.field(secret_key);
                self.field(session_token);
            }
        }
    }

    fn headers(&mut self, headers: &mut [Row]) {
        for row in headers {
            let name = row.name.to_ascii_lowercase();
            if is_credential_header(&name) && !harmless(&row.value) {
                row.value = self.variable(&name, &row.value);
            }
        }
    }

    fn rows(&mut self, rows: &mut [Row]) {
        for row in rows {
            if sensitive_field(&row.name) && !harmless(&row.value) {
                row.value = self.variable(&row.name, &row.value);
            }
        }
    }

    /// Query values named like credentials become references; the rest stays byte for byte. A
    /// fragment is never sent: one that carries a credential is dropped.
    fn url(&mut self, url: &str, at: &str) -> String {
        let (url, mut fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
        let carries = fragment
            .split(['#', '&', '?', '/', ';'])
            .filter_map(|pair| pair.split_once('='))
            .any(|(name, value)| sensitive_field(name) && !harmless(value));
        if carries {
            self.report.add(at, "a URL fragment with a credential");
            fragment = "";
        }
        let Some((base, query)) = url.split_once('?') else {
            return format!("{url}{fragment}");
        };
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((name, value)) if sensitive_field(name) && !harmless(value) => {
                    format!("{name}={}", self.variable(name, value))
                }
                _ => pair.to_owned(),
            })
            .collect();
        format!("{base}?{}{fragment}", pairs.join("&"))
    }

    fn request(&mut self, request: &mut Request) {
        user_info(request, self.report);
        authorization(request);
        self.auth(&mut request.auth);
        self.headers(&mut request.headers);
        let at = request.name.clone();
        request.url = self.url(&request.url, &at);
        self.rows(&mut request.params);
        if let Body::Form(fields) | Body::Multipart(fields) = &mut request.body {
            for field in fields {
                if let FieldValue::Text(text) = &mut field.value
                    && sensitive_field(&field.name)
                    && !harmless(text)
                {
                    *text = self.variable(&field.name, text);
                }
            }
        }
    }

    fn items(&mut self, items: &mut [Item]) {
        for item in items {
            match item {
                Item::Request(request) => self.request(request),
                Item::Folder(folder) => {
                    self.auth(&mut folder.folder.auth);
                    self.headers(&mut folder.folder.headers);
                    hide(&mut folder.folder.variables, &mut folder.secrets);
                    self.items(&mut folder.items);
                }
            }
        }
    }
}

/// Whether a value is a URL with a literal user or password. Without a scheme a password is
/// needed, so that a mail address is no URL.
fn has_user_info(value: &str) -> bool {
    let start = value.find("://").map(|at| at + 3);
    let rest = &value[start.unwrap_or(0)..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let Some((info, host)) = authority.rsplit_once('@') else {
        return false;
    };
    if info.contains(char::is_whitespace) || start.is_none() && !bare_user_info(info, host) {
        return false;
    }
    let (user, password) = info.split_once(':').unwrap_or((info, ""));
    !harmless(user) || !harmless(password)
}

/// Without a scheme, what tells `user:password@host` from a mail address, a `mailto:` link or
/// JSON: a password, a user part without quotes and braces, and something like a host after it.
fn bare_user_info(info: &str, host: &str) -> bool {
    let written = info.replace("{{", "").replace("}}", "");
    let lower = info.to_ascii_lowercase();
    info.contains(':')
        && !lower.starts_with("mailto:")
        && !written.contains(['"', '\'', '{', '}'])
        && host_like(host)
}

fn host_like(host: &str) -> bool {
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.contains(']') => (name, Some(port)),
        _ => (host, None),
    };
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':');
    !name.is_empty()
        && (name.starts_with("{{") || name.chars().all(plain))
        && port.is_none_or(|port| port.chars().all(|c| c.is_ascii_digit()))
}

/// Plain variables with a credential's name or a URL's password become secret ones.
fn hide(variables: &mut [Variable], secrets: &mut Vec<Secret>) {
    for variable in variables {
        if let VariableValue::Plain(value) = &variable.value
            && (sensitive_variable(&variable.name) && !harmless(value) || has_user_info(value))
        {
            secrets.push(Secret {
                name: variable.name.clone(),
                value: value.clone(),
            });
            variable.value = VariableValue::Secret;
        }
    }
}

fn may_take_auth(request: &Request) -> bool {
    matches!(request.auth, Auth::Inherit | Auth::None)
}

fn percent_decoded(text: &str) -> String {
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
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// `user:password@host`, with or without a scheme, becomes Basic auth; a URL with a user can't
/// be sent.
fn user_info(request: &mut Request, report: &mut Report) {
    let start = request.url.find("://").map_or(0, |at| at + 3);
    // A `://` behind the path belongs to a query.
    let start = if request.url[..start.saturating_sub(3)].contains(['/', '?', '#']) {
        0
    } else {
        start
    };
    let rest = &request.url[start..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let Some(at) = authority.rfind('@') else {
        return;
    };
    let (user, password) = authority[..at]
        .split_once(':')
        .unwrap_or((&authority[..at], ""));
    if may_take_auth(request) {
        request.auth = Auth::Basic {
            user_name: percent_decoded(user),
            password: SecretValue::Template(percent_decoded(password)),
        };
    } else {
        report.add(
            &request.name,
            "the user and password of the URL: the request has its own auth",
        );
    }
    request.url.replace_range(start..start + at + 1, "");
}

/// A single literal `Authorization: Bearer` or `Basic` header becomes the Auth tab's.
fn authorization(request: &mut Request) {
    if !may_take_auth(request) {
        return;
    }
    let mut found = request
        .headers
        .iter()
        .enumerate()
        .filter(|(_, row)| row.enabled && row.name.eq_ignore_ascii_case("authorization"));
    let (Some((at, row)), None) = (found.next(), found.next()) else {
        return;
    };
    if harmless(&row.value) {
        return;
    }
    let Some((scheme, rest)) = row.value.trim().split_once(' ') else {
        return;
    };
    let rest = rest.trim();
    let auth = if scheme.eq_ignore_ascii_case("bearer") {
        Some(Auth::Bearer {
            token: SecretValue::Template(rest.to_owned()),
        })
    } else if scheme.eq_ignore_ascii_case("basic") {
        STANDARD
            .decode(rest)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|pair| {
                let (user, password) = pair.split_once(':')?;
                Some(Auth::Basic {
                    user_name: user.to_owned(),
                    password: SecretValue::Template(password.to_owned()),
                })
            })
    } else {
        None
    };
    if let Some(auth) = auth {
        request.auth = auth;
        request.headers.remove(at);
    }
}

fn names(bundle: &Bundle) -> HashSet<String> {
    let mut names: HashSet<String> = HashSet::new();
    let mut add = |variables: &[Variable]| names.extend(variables.iter().map(|v| v.name.clone()));
    add(&bundle.collection.variables);
    for environment in &bundle.environments {
        add(&environment.environment.variables);
    }
    let mut pending: Vec<&Item> = bundle.items.iter().collect();
    while let Some(item) = pending.pop() {
        if let Item::Folder(folder) = item {
            add(&folder.folder.variables);
            pending.extend(&folder.items);
        }
    }
    names
}

pub(crate) fn move_out(bundle: &mut Bundle, seed: Seed) {
    let taken = names(bundle);
    let mut report = std::mem::take(&mut bundle.report);
    let mut vault = Vault {
        report: &mut report,
        seed,
        made: 0,
        taken,
        variables: Vec::new(),
        by_value: HashMap::new(),
        numbers: HashMap::new(),
        auth: Vec::new(),
    };
    vault.auth(&mut bundle.collection.auth);
    vault.headers(&mut bundle.collection.headers);
    hide(&mut bundle.collection.variables, &mut bundle.secrets);
    for environment in &mut bundle.environments {
        hide(
            &mut environment.environment.variables,
            &mut environment.secrets,
        );
    }
    vault.items(&mut bundle.items);
    let (moved, auth) = (vault.variables, vault.auth);
    bundle.report = report;
    for secret in moved {
        bundle.collection.variables.push(Variable {
            name: secret.name.clone(),
            value: VariableValue::Secret,
        });
        bundle.secrets.push(secret);
    }
    bundle.auth_secrets.extend(auth);
}
