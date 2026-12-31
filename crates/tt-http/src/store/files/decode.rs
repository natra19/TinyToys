//! From a parsed file to the model. Unknown keys are ignored; a known key of the wrong kind
//! makes the file invalid, so that a save never drops what was meant.

use std::ops::Range;

use toml_edit::{Item, TableLike, Value};

use crate::mask::is_credential_header;
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, Capture, CaptureKeep, CaptureSource,
    ClientAuthentication, Collection, Environment, FORMAT, FieldValue, Folder, HttpVersion, OAuth2,
    OAuthGrant, Request, RequestSettings, Row, SecretValue, TextBody, Variable, VariableValue,
};
use crate::vars;

pub(crate) struct Bad {
    pub span: Option<Range<usize>>,
    /// Names keys and kinds only, never a value.
    pub reason: String,
}

fn bad(item: &Item, key: &str, expected: &str) -> Bad {
    Bad {
        span: item.span(),
        reason: format!("{key} must be {expected}"),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Reader<'a>(&'a dyn TableLike);

impl<'a> Reader<'a> {
    pub fn new(table: &'a dyn TableLike) -> Self {
        Self(table)
    }

    fn typed<T>(
        self,
        key: &str,
        expected: &str,
        read: impl FnOnce(&'a Item) -> Option<T>,
    ) -> Result<Option<T>, Bad> {
        match self.0.get(key) {
            None => Ok(None),
            Some(item) => read(item).map(Some).ok_or_else(|| bad(item, key, expected)),
        }
    }

    pub fn format(self) -> Result<u32, Bad> {
        self.typed("format", "a positive number", |item| {
            let format = item.as_integer()?;
            (format > 0).then(|| u32::try_from(format).unwrap_or(u32::MAX))
        })?
        .ok_or_else(|| Bad {
            span: None,
            reason: format!("format = {FORMAT} is missing"),
        })
    }

    fn optional(self, key: &str) -> Result<Option<String>, Bad> {
        self.typed(key, "a string", |item| item.as_str().map(str::to_owned))
    }

    fn text(self, key: &str) -> Result<String, Bad> {
        Ok(self.optional(key)?.unwrap_or_default())
    }

    fn flag(self, key: &str, default: bool) -> Result<bool, Bad> {
        Ok(self
            .typed(key, "true or false", Item::as_bool)?
            .unwrap_or(default))
    }

    /// One of `choices`; the first is the default.
    fn choice<T: Copy>(self, key: &str, choices: &[(&str, T)]) -> Result<T, Bad> {
        let found = self.typed(key, "one of the known words", |item| {
            let word = item.as_str()?;
            choices.iter().find(|(name, _)| *name == word).map(|c| c.1)
        })?;
        Ok(found.unwrap_or(choices[0].1))
    }

    fn strings(self, key: &str) -> Result<Vec<String>, Bad> {
        let list = self.typed(key, "a list of strings", |item| {
            item.as_array()?
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect()
        })?;
        Ok(list.unwrap_or_default())
    }

    fn table(self, key: &str) -> Result<Option<Reader<'a>>, Bad> {
        self.typed(key, "a table", |item| item.as_table_like().map(Reader))
    }

    fn rows<T>(
        self,
        key: &str,
        decode: impl Fn(Reader<'a>) -> Result<T, Bad>,
    ) -> Result<Vec<T>, Bad> {
        let tables: Option<Vec<Reader<'a>>> = self.typed(key, "a list of tables", |item| {
            if let Some(tables) = item.as_array_of_tables() {
                return Some(tables.iter().map(|t| Reader(t)).collect());
            }
            item.as_array()?
                .iter()
                .map(|value| match value {
                    Value::InlineTable(table) => Some(Reader(table)),
                    _ => None,
                })
                .collect()
        })?;
        tables.unwrap_or_default().into_iter().map(decode).collect()
    }

    fn name(self, fallback: &str) -> Result<String, Bad> {
        Ok(self
            .optional("name")?
            .unwrap_or_else(|| fallback.to_owned()))
    }

    fn secret(self, key: &str) -> Result<SecretValue, Bad> {
        let value = self.typed(key, "a string or { secret = \"<16 hex>\" }", |item| {
            if let Some(text) = item.as_str() {
                return Some(SecretValue::Template(text.to_owned()));
            }
            let reference = item.as_table_like()?.get("secret")?.as_str()?;
            is_reference(reference).then(|| SecretValue::Stored(reference.to_owned()))
        })?;
        Ok(value.unwrap_or_default())
    }
}

pub(crate) fn is_reference(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn auth_type(auth: &Auth) -> &'static str {
    match auth {
        Auth::Inherit => "inherit",
        Auth::None => "none",
        Auth::Basic { .. } => "basic",
        Auth::Bearer { .. } => "bearer",
        Auth::ApiKey { .. } => "api-key",
        Auth::OAuth2(_) => "oauth2",
        Auth::Digest { .. } => "digest",
        Auth::Aws { .. } => "aws",
        Auth::ClientCert => "client-cert",
    }
}

pub(crate) fn body_type(body: &Body) -> &'static str {
    match body {
        Body::None => "none",
        Body::Json(_) => "json",
        Body::Text(_) => "text",
        Body::Xml(_) => "xml",
        Body::Form(_) => "form",
        Body::Multipart(_) => "multipart",
        Body::File { .. } => "file",
        Body::Graphql { .. } => "graphql",
    }
}

fn auth(reader: Reader<'_>) -> Result<Auth, Bad> {
    let Some(table) = reader.table("auth")? else {
        return Ok(Auth::Inherit);
    };
    let kind = table.text("type")?;
    Ok(match kind.as_str() {
        "inherit" | "" => Auth::Inherit,
        "none" => Auth::None,
        "basic" => Auth::Basic {
            user_name: table.text("user_name")?,
            password: table.secret("password")?,
        },
        "bearer" => Auth::Bearer {
            token: table.secret("token")?,
        },
        "api-key" => Auth::ApiKey {
            name: table.text("name")?,
            value: table.secret("value")?,
            placement: table.choice(
                "send_in",
                &[
                    ("header", ApiKeyPlacement::Header),
                    ("query", ApiKeyPlacement::Query),
                ],
            )?,
        },
        "oauth2" => Auth::OAuth2(oauth2(table)?),
        "digest" => Auth::Digest {
            user_name: table.text("user_name")?,
            password: table.secret("password")?,
        },
        "aws" => Auth::Aws {
            access_key: table.secret("access_key")?,
            secret_key: table.secret("secret_key")?,
            session_token: table.secret("session_token")?,
            region: table.text("region")?,
            service: table.text("service")?,
        },
        "client-cert" => Auth::ClientCert,
        _ => {
            return Err(Bad {
                span: table.0.get("type").and_then(Item::span),
                reason: "unknown auth type".to_owned(),
            });
        }
    })
}

fn oauth2(table: Reader<'_>) -> Result<OAuth2, Bad> {
    let port = table.typed("redirect_port", "a port number", |item| {
        u16::try_from(item.as_integer()?).ok()
    })?;
    Ok(OAuth2 {
        grant: table.choice(
            "grant",
            &[
                ("authorization_code", OAuthGrant::AuthorizationCode),
                ("client_credentials", OAuthGrant::ClientCredentials),
            ],
        )?,
        authorization_url: table.text("authorization_url")?,
        token_url: table.text("token_url")?,
        client_id: table.text("client_id")?,
        client_secret: table.secret("client_secret")?,
        scope: table.text("scope")?,
        client_authentication: table.choice(
            "client_authentication",
            &[
                ("basic_header", ClientAuthentication::BasicHeader),
                ("body", ClientAuthentication::Body),
            ],
        )?,
        redirect_port: port,
    })
}

fn row(table: Reader<'_>) -> Result<Row, Bad> {
    Ok(Row {
        name: table.text("name")?,
        value: table.text("value")?,
        enabled: table.flag("enabled", true)?,
    })
}

fn variable(table: Reader<'_>) -> Result<Variable, Bad> {
    let value = if table.flag("secret", false)? {
        VariableValue::Secret
    } else {
        VariableValue::Plain(table.text("value")?)
    };
    Ok(Variable {
        name: table.text("name")?,
        value,
    })
}

fn field(table: Reader<'_>) -> Result<BodyField, Bad> {
    let value = match table.optional("file")? {
        Some(path) => FieldValue::File(path),
        None => FieldValue::Text(table.text("value")?),
    };
    Ok(BodyField {
        name: table.text("name")?,
        value,
        content_type: table.optional("content_type")?,
        enabled: table.flag("enabled", true)?,
    })
}

fn body(reader: Reader<'_>) -> Result<Body, Bad> {
    let Some(table) = reader.table("body")? else {
        return Ok(Body::None);
    };
    let text = || -> Result<TextBody, Bad> {
        Ok(TextBody {
            text: table.text("text")?,
            content_type: table.optional("content_type")?,
        })
    };
    let kind = table.text("type")?;
    Ok(match kind.as_str() {
        "none" | "" => Body::None,
        "json" => Body::Json(text()?),
        "text" => Body::Text(text()?),
        "xml" => Body::Xml(text()?),
        "form" => Body::Form(table.rows("fields", field)?),
        "multipart" => Body::Multipart(table.rows("fields", field)?),
        "file" => Body::File {
            file: table.text("file")?,
            content_type: table.optional("content_type")?,
        },
        "graphql" => Body::Graphql {
            query: table.text("query")?,
            variables: table.text("variables")?,
        },
        _ => {
            return Err(Bad {
                span: table.0.get("type").and_then(Item::span),
                reason: "unknown body type".to_owned(),
            });
        }
    })
}

fn settings(reader: Reader<'_>) -> Result<RequestSettings, Bad> {
    let Some(table) = reader.table("settings")? else {
        return Ok(RequestSettings::default());
    };
    Ok(RequestSettings {
        timeout_ms: table.typed("timeout_ms", "a number of milliseconds", |item| {
            u32::try_from(item.as_integer()?).ok()
        })?,
        follow_redirects: table.typed("follow_redirects", "true or false", Item::as_bool)?,
        http_version: table.choice(
            "http_version",
            &[
                ("automatic", HttpVersion::Automatic),
                ("1.1", HttpVersion::Http11),
            ],
        )?,
    })
}

fn capture(table: Reader<'_>) -> Result<Capture, Bad> {
    Ok(Capture {
        from: table.choice(
            "from",
            &[
                ("status", CaptureSource::Status),
                ("header", CaptureSource::Header),
                ("cookie", CaptureSource::Cookie),
                ("json", CaptureSource::Json),
            ],
        )?,
        path: table.text("path")?,
        variable: table.text("variable")?,
        secret: table.flag("secret", false)?,
        keep: table.choice(
            "keep",
            &[
                ("until-closed", CaptureKeep::UntilClosed),
                ("on-this-pc", CaptureKeep::OnThisPc),
            ],
        )?,
    })
}

pub(crate) fn collection(reader: Reader<'_>, fallback: &str) -> Result<Collection, Bad> {
    Ok(Collection {
        format: FORMAT,
        id: reader.text("id")?,
        name: reader.name(fallback)?,
        order: reader.strings("order")?,
        auth: auth(reader)?,
        headers: reader.rows("headers", row)?,
        variables: reader.rows("variables", variable)?,
    })
}

pub(crate) fn folder(reader: Reader<'_>, fallback: &str) -> Result<Folder, Bad> {
    Ok(Folder {
        format: FORMAT,
        name: reader.name(fallback)?,
        order: reader.strings("order")?,
        auth: auth(reader)?,
        headers: reader.rows("headers", row)?,
        variables: reader.rows("variables", variable)?,
    })
}

pub(crate) fn environment(reader: Reader<'_>, fallback: &str) -> Result<Environment, Bad> {
    Ok(Environment {
        format: FORMAT,
        name: reader.name(fallback)?,
        variables: reader.rows("variables", variable)?,
    })
}

pub(crate) fn request(reader: Reader<'_>, fallback: &str) -> Result<Request, Bad> {
    Ok(Request {
        format: FORMAT,
        name: reader.name(fallback)?,
        method: reader
            .optional("method")?
            .unwrap_or_else(|| "GET".to_owned()),
        url: reader.text("url")?,
        description: reader.text("description")?,
        skip_headers: reader.strings("skip_headers")?,
        params: reader.rows("params", row)?,
        headers: reader.rows("headers", row)?,
        auth: auth(reader)?,
        body: body(reader)?,
        settings: settings(reader)?,
        captures: reader.rows("captures", capture)?,
    })
}

/// Header rows that put a literal secret into the file, for the warning on save.
pub fn literal_secret_headers(headers: &[Row]) -> Vec<&str> {
    headers
        .iter()
        .filter(|row| {
            is_credential_header(&row.name)
                && !row.value.trim().is_empty()
                && vars::references(&row.value).is_empty()
        })
        .map(|row| row.name.as_str())
        .collect()
}
