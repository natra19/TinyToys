//! A Postman 2.1 collection and one environment file per environment.

use serde_json::{Map, Value, json};

use super::budget::{request_bytes, row_bytes};
use super::merge::{self, Inherited};
use super::{Export, ExportError, ExportFile, Notes, Options, prepare, refused};
use crate::import::{Bundle, Item, Secret};
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, ClientAuthentication, FieldValue, OAuthGrant, Request,
    Row, TextBody, Variable, VariableValue,
};
use crate::store::names::slug;

const SCHEMA: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

pub fn export(bundle: &Bundle, options: Options<'_>) -> Export {
    try_export(bundle, options, &|| false).unwrap_or_else(refused)
}

/// As [`export`], with the reason when nothing is built. `cancelled` is asked throughout.
pub fn try_export<'a>(
    bundle: &Bundle,
    options: Options<'a>,
    cancelled: &'a dyn Fn() -> bool,
) -> Result<Export, ExportError> {
    let (copy, mut notes) = prepare(bundle, options, cancelled)?;
    let above: Inherited = Vec::new().into();
    let inherited = merge::level(&above, &copy.collection.headers);
    let mut items = items(&copy.items, &inherited, "", &mut notes)?;
    if !copy.collection.headers.is_empty() {
        notes.add(
            &copy.collection.name,
            "collection headers: they are written into each request",
        );
    }
    let mut collection = Map::new();
    collection.insert(
        "info".to_owned(),
        json!({ "name": copy.collection.name, "schema": SCHEMA }),
    );
    collection.insert("item".to_owned(), Value::Array(std::mem::take(&mut items)));
    if let Some(auth) = auth(&copy.collection.auth) {
        collection.insert("auth".to_owned(), auth);
    }
    let list = variables(&copy.collection.variables, &copy.secrets, &mut notes)?;
    if !list.is_empty() {
        collection.insert("variable".to_owned(), Value::Array(list));
    }
    let stem = slug(&copy.collection.name, "collection");
    let mut files = vec![ExportFile {
        name: format!("{stem}.postman_collection.json"),
        bytes: notes.budget.json(&Value::Object(collection))?,
    }];
    let mut taken = Vec::new();
    for environment in &copy.environments {
        let name = &environment.environment.name;
        let values: Vec<Value> = variables(
            &environment.environment.variables,
            &environment.secrets,
            &mut notes,
        )?
        .into_iter()
        .map(|mut v| {
            v["enabled"] = json!(true);
            v
        })
        .collect();
        let base = slug(name, "environment");
        let mut file = format!("{base}.postman_environment.json");
        let mut number = 1;
        while taken.contains(&file) {
            number += 1;
            file = format!("{base}-{number}.postman_environment.json");
        }
        taken.push(file.clone());
        files.push(ExportFile {
            name: file,
            bytes: notes.budget.json(&json!({
                "name": name,
                "values": values,
                "_postman_variable_scope": "environment",
            }))?,
        });
    }
    Ok(Export {
        files,
        left_out: notes.left_out,
        has_secret: notes.has_secret,
    })
}

fn variables(
    variables: &[Variable],
    secrets: &[Secret],
    notes: &mut Notes,
) -> Result<Vec<Value>, ExportError> {
    let options = notes.options;
    variables
        .iter()
        .map(|variable| {
            Ok(match &variable.value {
                VariableValue::Plain(value) => {
                    notes.budget.take(variable.name.len() + value.len() + 128)?;
                    json!({ "key": variable.name, "value": value, "type": "default" })
                }
                VariableValue::Secret => {
                    let value = secrets
                        .iter()
                        .find(|s| s.name == variable.name && options.include_secrets)
                        .map_or("", |s| s.value.as_str());
                    notes.budget.take(variable.name.len() + value.len() + 128)?;
                    json!({ "key": variable.name, "value": value, "type": "secret" })
                }
            })
        })
        .collect()
}

/// `inherited` holds the headers of the levels above.
fn items<'a>(
    items_: &'a [Item],
    inherited: &Inherited<'a>,
    at: &str,
    notes: &mut Notes,
) -> Result<Vec<Value>, ExportError> {
    items_
        .iter()
        .map(|item| match item {
            Item::Request(request) => {
                let here = format!("{at}{}", request.name);
                request_item(request, inherited, &here, notes)
            }
            Item::Folder(folder) => {
                let here = format!("{at}{}/", folder.folder.name);
                if !folder.folder.headers.is_empty() {
                    notes.add(&here, "folder headers: they are written into each request");
                }
                notes.budget.take(folder.folder.name.len() + 128)?;
                let below = merge::level(inherited, &folder.folder.headers);
                let inner = items(&folder.items, &below, &here, notes)?;
                let mut object = json!({ "name": folder.folder.name, "item": inner });
                if let Some(auth) = auth(&folder.folder.auth) {
                    object["auth"] = auth;
                }
                let list = variables(&folder.folder.variables, &folder.secrets, notes)?;
                if !list.is_empty() {
                    object["variable"] = Value::Array(list);
                }
                Ok(object)
            }
        })
        .collect()
}

fn row(row: &Row) -> Value {
    let mut value = json!({ "key": row.name, "value": row.value });
    if !row.enabled {
        value["disabled"] = json!(true);
    }
    value
}

fn request_item(
    request: &Request,
    inherited: &Inherited<'_>,
    at: &str,
    notes: &mut Notes,
) -> Result<Value, ExportError> {
    notes.budget.take(request_bytes(request))?;
    let merged = merge::headers(inherited, request);
    notes
        .budget
        .take(merged.iter().map(|header| row_bytes(header)).sum())?;
    let mut headers: Vec<Value> = merged.into_iter().map(row).collect();
    let mut object = Map::new();
    object.insert("method".to_owned(), json!(request.method));
    object.insert("url".to_owned(), url(request, at, notes));
    if let Some((body, content_type)) = body(&request.body, at, notes) {
        object.insert("body".to_owned(), body);
        if let Some(content_type) = content_type {
            headers.push(json!({
                "key": "Content-Type",
                "value": content_type,
                "description": "tinytoys:body-type",
            }));
        }
    }
    object.insert("header".to_owned(), Value::Array(headers));
    if let Some(auth) = auth(&request.auth) {
        object.insert("auth".to_owned(), auth);
    }
    if !request.description.is_empty() {
        object.insert("description".to_owned(), json!(request.description));
    }
    let mut item = json!({ "name": request.name, "request": Value::Object(object) });
    if let Some(follow) = request.settings.follow_redirects {
        item["protocolProfileBehavior"] = json!({ "followRedirects": follow });
    }
    Ok(item)
}

fn url(request: &Request, at: &str, notes: &mut Notes) -> Value {
    let raw = &request.url;
    let without_fragment = raw.split('#').next().unwrap_or_default();
    let query = without_fragment.split_once('?').map(|(_, query)| query);
    if query.is_none() && request.params.is_empty() {
        return json!({ "raw": raw });
    }
    if without_fragment.len() < raw.len() {
        notes.add(at, "the URL fragment");
    }
    let mut rows: Vec<Value> = query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => json!({ "key": key, "value": value }),
            None => json!({ "key": pair, "value": null }),
        })
        .collect();
    rows.extend(request.params.iter().map(row));
    json!({ "raw": raw, "query": rows })
}

fn field(field: &BodyField) -> Value {
    let mut value = match &field.value {
        FieldValue::Text(text) => json!({ "key": field.name, "value": text, "type": "text" }),
        FieldValue::File(path) => json!({ "key": field.name, "src": path, "type": "file" }),
    };
    if let Some(content_type) = &field.content_type {
        value["contentType"] = json!(content_type);
    }
    if !field.enabled {
        value["disabled"] = json!(true);
    }
    value
}

/// The body and, where it has its own, its content type.
fn body<'a>(body: &'a Body, at: &str, notes: &mut Notes) -> Option<(Value, Option<&'a str>)> {
    let raw = |text: &'a TextBody, language: &str| {
        let value = json!({
            "mode": "raw",
            "raw": text.text,
            "options": { "raw": { "language": language } },
        });
        Some((value, text.content_type.as_deref()))
    };
    match body {
        Body::None => None,
        Body::Json(text) => raw(text, "json"),
        Body::Xml(text) => raw(text, "xml"),
        Body::Text(text) => raw(text, "text"),
        Body::Form(fields) => {
            if fields
                .iter()
                .any(|f| matches!(f.value, FieldValue::File(_)))
            {
                notes.add(at, "a file row of a form body");
            }
            let fields: Vec<Value> = fields
                .iter()
                .filter(|f| matches!(f.value, FieldValue::Text(_)))
                .map(self::field)
                .collect();
            Some((json!({ "mode": "urlencoded", "urlencoded": fields }), None))
        }
        Body::Multipart(fields) => {
            let fields: Vec<Value> = fields.iter().map(self::field).collect();
            Some((json!({ "mode": "formdata", "formdata": fields }), None))
        }
        Body::File { file, content_type } => Some((
            json!({ "mode": "file", "file": { "src": file } }),
            content_type.as_deref(),
        )),
        Body::Graphql { query, variables } => Some((
            json!({
                "mode": "graphql",
                "graphql": { "query": query, "variables": variables },
            }),
            None,
        )),
    }
}

fn attributes(kind: &str, pairs: &[(&str, &str)]) -> Value {
    let list: Vec<Value> = pairs
        .iter()
        .map(|(key, value)| json!({ "key": key, "value": value, "type": "string" }))
        .collect();
    json!({ "type": kind, kind: list })
}

/// `None` leaves the level inheriting. Secret fields are templates by now.
fn auth(auth: &Auth) -> Option<Value> {
    use crate::model::SecretValue::{Stored, Template};
    let text = |value: &crate::model::SecretValue| match value {
        Template(text) => text.clone(),
        Stored(_) => String::new(),
    };
    Some(match auth {
        Auth::Inherit => return None,
        Auth::None | Auth::ClientCert => json!({ "type": "noauth" }),
        Auth::Basic {
            user_name,
            password,
        } => attributes(
            "basic",
            &[("username", user_name), ("password", &text(password))],
        ),
        Auth::Digest {
            user_name,
            password,
        } => attributes(
            "digest",
            &[("username", user_name), ("password", &text(password))],
        ),
        Auth::Bearer { token } => attributes("bearer", &[("token", &text(token))]),
        Auth::ApiKey {
            name,
            value,
            placement,
        } => attributes(
            "apikey",
            &[
                ("key", name),
                ("value", &text(value)),
                (
                    "in",
                    match placement {
                        ApiKeyPlacement::Header => "header",
                        ApiKeyPlacement::Query => "query",
                    },
                ),
            ],
        ),
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => attributes(
            "awsv4",
            &[
                ("accessKey", &text(access_key)),
                ("secretKey", &text(secret_key)),
                ("sessionToken", &text(session_token)),
                ("region", region),
                ("service", service),
            ],
        ),
        Auth::OAuth2(oauth) => {
            let grant = match oauth.grant {
                OAuthGrant::AuthorizationCode => "authorization_code_with_pkce",
                OAuthGrant::ClientCredentials => "client_credentials",
            };
            let client = match oauth.client_authentication {
                ClientAuthentication::BasicHeader => "header",
                ClientAuthentication::Body => "body",
            };
            let redirect = oauth
                .redirect_port
                .map(|port| format!("http://127.0.0.1:{port}/callback"))
                .unwrap_or_default();
            attributes(
                "oauth2",
                &[
                    ("grant_type", grant),
                    ("authUrl", &oauth.authorization_url),
                    ("accessTokenUrl", &oauth.token_url),
                    ("clientId", &oauth.client_id),
                    ("clientSecret", &text(&oauth.client_secret)),
                    ("scope", &oauth.scope),
                    ("client_authentication", client),
                    ("redirect_uri", &redirect),
                ],
            )
        }
    })
}
