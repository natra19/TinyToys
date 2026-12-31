//! Changes to the body of a request: its kind, the rows of a form or multipart body, the file
//! and the GraphQL texts.

use tt_http::model::{Body, BodyField, FieldValue, Request, TextBody};

/// The segments of the body type, in order.
pub(crate) const NONE: usize = 0;
pub(crate) const FORM: usize = 4;
pub(crate) const MULTIPART: usize = 5;
pub(crate) const FILE: usize = 6;
pub(crate) const GRAPHQL: usize = 7;

pub(crate) fn body_kind(body: &Body) -> usize {
    match body {
        Body::None => NONE,
        Body::Json(_) => 1,
        Body::Text(_) => 2,
        Body::Xml(_) => 3,
        Body::Form(_) => FORM,
        Body::Multipart(_) => MULTIPART,
        Body::File { .. } => FILE,
        Body::Graphql { .. } => GRAPHQL,
    }
}

/// The text of the editor; the query of GraphQL.
pub(crate) fn body_text(body: &Body) -> &str {
    match body {
        Body::Json(text) | Body::Text(text) | Body::Xml(text) => &text.text,
        Body::Graphql { query, .. } => query,
        _ => "",
    }
}

pub(crate) fn set_body_text(body: &mut Body, new: &str) {
    match body {
        Body::Json(text) | Body::Text(text) | Body::Xml(text) => new.clone_into(&mut text.text),
        Body::Graphql { query, .. } => new.clone_into(query),
        _ => {}
    }
}

/// What a switch of kind would lose; it comes back when the kind does.
#[derive(Default)]
pub(crate) struct Spare {
    text: String,
    fields: Vec<BodyField>,
    file: (String, Option<String>),
    graphql: (String, String),
}

fn is_file(field: &BodyField) -> bool {
    matches!(field.value, FieldValue::File(_))
}

/// Switches the kind, keeping what was typed.
pub(crate) fn set_body_kind(body: &mut Body, kind: usize, spare: &mut Spare) {
    if kind == body_kind(body) {
        return;
    }
    match std::mem::take(body) {
        Body::Json(text) | Body::Text(text) | Body::Xml(text) => spare.text = text.text,
        // the file rows a form can't show stay beside its own
        Body::Form(mut fields) => {
            fields.extend(spare.fields.drain(..).filter(is_file));
            spare.fields = fields;
        }
        Body::Multipart(fields) => spare.fields = fields,
        Body::File { file, content_type } => spare.file = (file, content_type),
        Body::Graphql { query, variables } => spare.graphql = (query, variables),
        Body::None => {}
    }
    let text = || TextBody {
        text: spare.text.clone(),
        content_type: None,
    };
    *body = match kind {
        1 => Body::Json(text()),
        2 => Body::Text(text()),
        3 => Body::Xml(text()),
        FORM => Body::Form(
            spare
                .fields
                .iter()
                .filter(|f| !is_file(f))
                .cloned()
                .collect(),
        ),
        MULTIPART => Body::Multipart(spare.fields.clone()),
        FILE => Body::File {
            file: spare.file.0.clone(),
            content_type: spare.file.1.clone(),
        },
        GRAPHQL => Body::Graphql {
            query: spare.graphql.0.clone(),
            variables: spare.graphql.1.clone(),
        },
        _ => Body::None,
    };
}

/// Choosing GraphQL also sets the method: it is sent with POST.
pub(crate) fn choose(request: &mut Request, kind: usize, spare: &mut Spare) {
    set_body_kind(&mut request.body, kind, spare);
    if kind == GRAPHQL {
        "POST".clone_into(&mut request.method);
    }
}

pub(crate) fn fields(body: &Body) -> &[BodyField] {
    match body {
        Body::Form(fields) | Body::Multipart(fields) => fields,
        _ => &[],
    }
}

fn fields_mut(body: &mut Body) -> Option<&mut Vec<BodyField>> {
    match body {
        Body::Form(fields) | Body::Multipart(fields) => Some(fields),
        _ => None,
    }
}

fn empty_row(value: FieldValue) -> BodyField {
    BodyField {
        name: String::new(),
        value,
        content_type: None,
        enabled: true,
    }
}

/// Writes a cell of the form table; an index past the end adds a row.
pub(crate) fn form(body: &mut Body, index: usize, name: Option<&str>, value: Option<&str>) {
    let Some(fields) = fields_mut(body) else {
        return;
    };
    if index >= fields.len() {
        fields.push(empty_row(FieldValue::Text(String::new())));
    }
    let at = index.min(fields.len() - 1);
    let field = &mut fields[at];
    if let Some(name) = name {
        name.clone_into(&mut field.name);
    }
    if let Some(value) = value {
        match &mut field.value {
            FieldValue::Text(old) | FieldValue::File(old) => value.clone_into(old),
        }
    }
}

pub(crate) fn toggle_row(body: &mut Body, at: usize) {
    if let Some(field) = fields_mut(body).and_then(|fields| fields.get_mut(at)) {
        field.enabled ^= true;
    }
}

pub(crate) fn remove_row(body: &mut Body, at: usize) {
    if let Some(fields) = fields_mut(body)
        && at < fields.len()
    {
        fields.remove(at);
    }
}

/// `Add file`: a file row of a multipart body, still without a path.
pub(crate) fn add_file_row(body: &mut Body) {
    if let Body::Multipart(fields) = body {
        fields.push(empty_row(FieldValue::File(String::new())));
    }
}

/// Puts a chosen path into a file row, or into the file body.
pub(crate) fn set_file(body: &mut Body, row: Option<usize>, path: &str) {
    match (body, row) {
        (Body::File { file, .. }, None) => path.clone_into(file),
        (Body::Multipart(fields), Some(row)) => {
            if let Some(field) = fields.get_mut(row) {
                if field.name.is_empty() {
                    "file".clone_into(&mut field.name);
                }
                field.value = FieldValue::File(path.to_owned());
            }
        }
        _ => {}
    }
}

/// The row of the `index`-th file that is sent: assembly keeps the checked rows in order and
/// leaves out those with neither a name nor a value. `None` for the file body.
pub(crate) fn file_row(body: &Body, index: usize) -> Option<Option<usize>> {
    match body {
        Body::File { .. } => (index == 0).then_some(None),
        Body::Multipart(fields) => fields
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.enabled
                    && matches!(&f.value, FieldValue::File(path)
                        if !(f.name.is_empty() && path.is_empty()))
            })
            .nth(index)
            .map(|(at, _)| Some(at)),
        _ => None,
    }
}
