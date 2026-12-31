//! The body and its `Content-Type`.

use serde_json::Value;

use super::AssembleError;
use super::wire::{Part, PartValue, WireBody, has_line_break};
use crate::mask::{Marked, form_encode};
use crate::model::{Body, BodyField, FieldValue, TextBody};
use crate::vars::Resolver;

pub(crate) struct Built {
    pub body: WireBody,
    /// Used when no `Content-Type` is typed or unchecked.
    pub content_type: Option<Marked>,
}

pub(crate) fn build(
    resolver: &mut Resolver,
    body: &Body,
    boundary: &str,
) -> Result<Built, AssembleError> {
    let built = match body {
        Body::None => Built {
            body: WireBody::None,
            content_type: None,
        },
        Body::Json(text) => text_body(resolver, text, "application/json")?,
        Body::Text(text) => text_body(resolver, text, "text/plain")?,
        Body::Xml(text) => text_body(resolver, text, "application/xml")?,
        Body::Form(fields) => Built {
            body: WireBody::Text(form(resolver, fields)?),
            content_type: Some(Marked::plain("application/x-www-form-urlencoded")),
        },
        Body::Multipart(fields) => Built {
            body: WireBody::Multipart(parts(resolver, fields)?),
            content_type: Some(Marked::plain(format!(
                "multipart/form-data; boundary={boundary}"
            ))),
        },
        Body::File { file, content_type } => Built {
            body: WireBody::File {
                path: resolver.resolve(file)?,
            },
            content_type: Some(match content_type {
                Some(typed) => resolver.resolve(typed)?,
                None => Marked::plain("application/octet-stream"),
            }),
        },
        Body::Graphql { query, variables } => Built {
            body: WireBody::Text(graphql(resolver, query, variables)?),
            content_type: Some(Marked::plain("application/json")),
        },
    };
    Ok(built)
}

fn text_body(
    resolver: &mut Resolver,
    body: &TextBody,
    default_type: &str,
) -> Result<Built, AssembleError> {
    let content_type = match &body.content_type {
        Some(typed) => resolver.resolve(typed)?,
        None => Marked::plain(default_type),
    };
    Ok(Built {
        body: WireBody::Text(resolver.resolve(&body.text)?),
        content_type: Some(content_type),
    })
}

fn set(fields: &[BodyField]) -> impl Iterator<Item = &BodyField> {
    fields.iter().filter(|field| {
        let blank = match &field.value {
            FieldValue::Text(text) | FieldValue::File(text) => text.is_empty(),
        };
        field.enabled && !(field.name.is_empty() && blank)
    })
}

fn form(resolver: &mut Resolver, fields: &[BodyField]) -> Result<Marked, AssembleError> {
    let mut out = Marked::default();
    for field in set(fields) {
        let FieldValue::Text(value) = &field.value else {
            return Err(AssembleError::FormFile);
        };
        if !out.is_empty() {
            out.push_str("&");
        }
        out.push(&resolver.resolve(&field.name)?.map(form_encode));
        out.push_str("=");
        out.push(&resolver.resolve(value)?.map(form_encode));
    }
    Ok(out)
}

fn parts(resolver: &mut Resolver, fields: &[BodyField]) -> Result<Vec<Part>, AssembleError> {
    set(fields)
        .map(|field| {
            let name = resolver.resolve(&field.name)?;
            let value = match &field.value {
                FieldValue::Text(text) => PartValue::Text(resolver.resolve(text)?),
                FieldValue::File(path) => PartValue::File(resolver.resolve(path)?),
            };
            let content_type = match &field.content_type {
                Some(typed) => {
                    let typed = resolver.resolve(typed)?;
                    // It becomes a header of the part.
                    if has_line_break(typed.expose()) {
                        return Err(AssembleError::HeaderLineBreak("Content-Type".to_owned()));
                    }
                    Some(typed)
                }
                None => None,
            };
            Ok(Part {
                name,
                value,
                content_type,
            })
        })
        .collect()
}

fn json_escape(text: &str) -> String {
    let quoted = Value::from(text).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// `{"query":…,"variables":…}` with the variables as written, so numbers keep their digits.
fn graphql(resolver: &mut Resolver, query: &str, variables: &str) -> Result<Marked, AssembleError> {
    let mut out = Marked::plain(r#"{"query":""#);
    out.push(&resolver.resolve(query)?.map(json_escape));
    out.push_str("\"");
    let variables = resolver.resolve(variables)?;
    if !variables.expose().trim().is_empty() {
        serde_json::from_str::<Value>(variables.expose())
            .map_err(|_| AssembleError::GraphqlVariables)?;
        out.push_str(r#","variables":"#);
        out.push(&variables);
    }
    out.push_str("}");
    Ok(out)
}
