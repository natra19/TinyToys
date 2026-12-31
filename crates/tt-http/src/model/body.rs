//! `[body]`. Relative file paths use `/` and are relative to the collection folder.

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Body {
    #[default]
    None,
    Json(TextBody),
    Text(TextBody),
    Xml(TextBody),
    Form(Vec<BodyField>),
    Multipart(Vec<BodyField>),
    File {
        file: String,
        content_type: Option<String>,
    },
    Graphql {
        query: String,
        variables: String,
    },
}

/// A body typed in the editor.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TextBody {
    pub text: String,
    /// `None` means the type of the body kind.
    pub content_type: Option<String>,
}

/// One row of `[[body.fields]]`.
#[derive(Clone, PartialEq, Eq)]
pub struct BodyField {
    pub name: String,
    pub value: FieldValue,
    pub content_type: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    /// Path of a file read when the request is sent.
    File(String),
}

opaque_debug!(Body, TextBody, BodyField, FieldValue);
