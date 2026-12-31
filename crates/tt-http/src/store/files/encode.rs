//! The canonical form of each file: fixed key order, defaults left out.

use toml_edit::{Array, ArrayOfTables, InlineTable, Item, Table, Value};

use super::private::Codec;
use super::text::string;
use super::{Bad, Over, Reader, decode};
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, Capture, CaptureKeep, CaptureSource,
    ClientAuthentication, Collection, Environment, FieldValue, Folder, HttpVersion, OAuth2,
    OAuthGrant, Request, RequestSettings, Row, SecretValue, Variable, VariableValue,
};
use crate::store::limits;

fn put(table: &mut Table, key: &str, value: impl Into<Value>) {
    table.insert(key, Item::Value(value.into()));
}

fn put_str(table: &mut Table, key: &str, text: &str) {
    put(table, key, string(text));
}

/// Left out when empty.
fn put_text(table: &mut Table, key: &str, text: &str) {
    if !text.is_empty() {
        put_str(table, key, text);
    }
}

fn put_strings(table: &mut Table, key: &str, list: &[String]) {
    if !list.is_empty() {
        let array: Array = list.iter().map(|text| string(text)).collect();
        put(table, key, array);
    }
}

fn put_rows<T>(table: &mut Table, key: &str, rows: &[T], encode: impl Fn(&T) -> Table) {
    if !rows.is_empty() {
        let array: ArrayOfTables = rows.iter().map(encode).collect();
        table.insert(key, Item::ArrayOfTables(array));
    }
}

fn row(row: &Row) -> Table {
    let mut table = Table::new();
    put_str(&mut table, "name", &row.name);
    put_str(&mut table, "value", &row.value);
    if !row.enabled {
        put(&mut table, "enabled", false);
    }
    table
}

fn variable(variable: &Variable) -> Table {
    let mut table = Table::new();
    put_str(&mut table, "name", &variable.name);
    match &variable.value {
        VariableValue::Plain(value) => put_str(&mut table, "value", value),
        VariableValue::Secret => put(&mut table, "secret", true),
    }
    table
}

fn put_secret(table: &mut Table, key: &str, secret: &SecretValue) {
    match secret {
        SecretValue::Template(text) => put_text(table, key, text),
        SecretValue::Stored(reference) => {
            let mut inline = InlineTable::new();
            inline.insert("secret", string(reference));
            put(table, key, inline);
        }
    }
}

fn auth(auth: &Auth) -> Table {
    let mut table = Table::new();
    put_str(&mut table, "type", decode::auth_type(auth));
    match auth {
        Auth::Inherit | Auth::None | Auth::ClientCert => {}
        Auth::Basic {
            user_name,
            password,
        }
        | Auth::Digest {
            user_name,
            password,
        } => {
            put_text(&mut table, "user_name", user_name);
            put_secret(&mut table, "password", password);
        }
        Auth::Bearer { token } => put_secret(&mut table, "token", token),
        Auth::ApiKey {
            name,
            value,
            placement,
        } => {
            put_text(&mut table, "name", name);
            put_secret(&mut table, "value", value);
            if *placement == ApiKeyPlacement::Query {
                put_str(&mut table, "send_in", "query");
            }
        }
        Auth::OAuth2(oauth) => oauth2(&mut table, oauth),
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            put_secret(&mut table, "access_key", access_key);
            put_secret(&mut table, "secret_key", secret_key);
            put_secret(&mut table, "session_token", session_token);
            put_text(&mut table, "region", region);
            put_text(&mut table, "service", service);
        }
    }
    table
}

fn oauth2(table: &mut Table, oauth: &OAuth2) {
    if oauth.grant == OAuthGrant::ClientCredentials {
        put_str(table, "grant", "client_credentials");
    }
    put_text(table, "authorization_url", &oauth.authorization_url);
    put_text(table, "token_url", &oauth.token_url);
    put_text(table, "client_id", &oauth.client_id);
    put_secret(table, "client_secret", &oauth.client_secret);
    put_text(table, "scope", &oauth.scope);
    if oauth.client_authentication == ClientAuthentication::Body {
        put_str(table, "client_authentication", "body");
    }
    if let Some(port) = oauth.redirect_port {
        put(table, "redirect_port", i64::from(port));
    }
}

fn put_auth(table: &mut Table, value: &Auth) {
    if *value != Auth::Inherit {
        table.insert("auth", Item::Table(auth(value)));
    }
}

fn field(field: &BodyField) -> Table {
    let mut table = Table::new();
    put_str(&mut table, "name", &field.name);
    match &field.value {
        FieldValue::Text(text) => put_str(&mut table, "value", text),
        FieldValue::File(path) => put_str(&mut table, "file", path),
    }
    if let Some(content_type) = &field.content_type {
        put_str(&mut table, "content_type", content_type);
    }
    if !field.enabled {
        put(&mut table, "enabled", false);
    }
    table
}

fn body(body: &Body) -> Table {
    let mut table = Table::new();
    put_str(&mut table, "type", decode::body_type(body));
    match body {
        Body::None => {}
        Body::Json(text) | Body::Text(text) | Body::Xml(text) => {
            if let Some(content_type) = &text.content_type {
                put_str(&mut table, "content_type", content_type);
            }
            put_text(&mut table, "text", &text.text);
        }
        Body::Form(fields) | Body::Multipart(fields) => {
            put_rows(&mut table, "fields", fields, field);
        }
        Body::File { file, content_type } => {
            if let Some(content_type) = content_type {
                put_str(&mut table, "content_type", content_type);
            }
            put_str(&mut table, "file", file);
        }
        Body::Graphql { query, variables } => {
            put_text(&mut table, "query", query);
            put_text(&mut table, "variables", variables);
        }
    }
    table
}

fn settings(settings: &RequestSettings) -> Table {
    let mut table = Table::new();
    if let Some(timeout) = settings.timeout_ms {
        put(&mut table, "timeout_ms", i64::from(timeout));
    }
    if let Some(follow) = settings.follow_redirects {
        put(&mut table, "follow_redirects", follow);
    }
    if settings.http_version == HttpVersion::Http11 {
        put_str(&mut table, "http_version", "1.1");
    }
    table
}

fn capture(capture: &Capture) -> Table {
    let mut table = Table::new();
    let from = match capture.from {
        CaptureSource::Status => "status",
        CaptureSource::Header => "header",
        CaptureSource::Cookie => "cookie",
        CaptureSource::Json => "json",
    };
    put_str(&mut table, "from", from);
    put_text(&mut table, "path", &capture.path);
    put_str(&mut table, "variable", &capture.variable);
    if capture.secret {
        put(&mut table, "secret", true);
    }
    if capture.keep == CaptureKeep::OnThisPc {
        put_str(&mut table, "keep", "on-this-pc");
    }
    table
}

fn head(name: &str) -> Table {
    let mut table = Table::new();
    put(&mut table, "format", i64::from(crate::model::FORMAT));
    put_str(&mut table, "name", name);
    table
}

impl Codec for Collection {
    fn check(&self) -> Result<(), Over> {
        limits::check_collection(self)
    }

    #[allow(private_interfaces)]
    fn decode(reader: Reader<'_>, fallback: &str) -> Result<Self, Bad> {
        decode::collection(reader, fallback)
    }

    fn encode(&self) -> Table {
        let mut table = Table::new();
        put(&mut table, "format", i64::from(crate::model::FORMAT));
        put_text(&mut table, "id", &self.id);
        put_str(&mut table, "name", &self.name);
        put_strings(&mut table, "order", &self.order);
        put_auth(&mut table, &self.auth);
        put_rows(&mut table, "headers", &self.headers, row);
        put_rows(&mut table, "variables", &self.variables, variable);
        table
    }

    fn set_format(&mut self, format: u32) {
        self.format = format;
    }

    fn auth(&self) -> Option<&Auth> {
        Some(&self.auth)
    }
}

impl Codec for Folder {
    fn check(&self) -> Result<(), Over> {
        limits::check_folder(self)
    }

    #[allow(private_interfaces)]
    fn decode(reader: Reader<'_>, fallback: &str) -> Result<Self, Bad> {
        decode::folder(reader, fallback)
    }

    fn encode(&self) -> Table {
        let mut table = head(&self.name);
        put_strings(&mut table, "order", &self.order);
        put_auth(&mut table, &self.auth);
        put_rows(&mut table, "headers", &self.headers, row);
        put_rows(&mut table, "variables", &self.variables, variable);
        table
    }

    fn set_format(&mut self, format: u32) {
        self.format = format;
    }

    fn auth(&self) -> Option<&Auth> {
        Some(&self.auth)
    }
}

impl Codec for Environment {
    fn check(&self) -> Result<(), Over> {
        limits::check_environment(self)
    }

    #[allow(private_interfaces)]
    fn decode(reader: Reader<'_>, fallback: &str) -> Result<Self, Bad> {
        decode::environment(reader, fallback)
    }

    fn encode(&self) -> Table {
        let mut table = head(&self.name);
        put_rows(&mut table, "variables", &self.variables, variable);
        table
    }

    fn set_format(&mut self, format: u32) {
        self.format = format;
    }

    fn auth(&self) -> Option<&Auth> {
        None
    }
}

impl Codec for Request {
    fn check(&self) -> Result<(), Over> {
        limits::check_request(self)
    }

    #[allow(private_interfaces)]
    fn decode(reader: Reader<'_>, fallback: &str) -> Result<Self, Bad> {
        decode::request(reader, fallback)
    }

    fn encode(&self) -> Table {
        let mut table = head(&self.name);
        put_str(&mut table, "method", &self.method);
        put_str(&mut table, "url", &self.url);
        put_text(&mut table, "description", &self.description);
        put_strings(&mut table, "skip_headers", &self.skip_headers);
        put_rows(&mut table, "params", &self.params, row);
        put_rows(&mut table, "headers", &self.headers, row);
        put_auth(&mut table, &self.auth);
        if self.body != Body::None {
            table.insert("body", Item::Table(body(&self.body)));
        }
        let settings = settings(&self.settings);
        if !settings.is_empty() {
            table.insert("settings", Item::Table(settings));
        }
        put_rows(&mut table, "captures", &self.captures, capture);
        table
    }

    fn set_format(&mut self, format: u32) {
        self.format = format;
    }

    fn auth(&self) -> Option<&Auth> {
        Some(&self.auth)
    }
}
