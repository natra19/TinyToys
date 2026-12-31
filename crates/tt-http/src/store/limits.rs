//! What a collection file may hold, apart from its size. Import keeps below the same limits, and
//! a save refuses what a load would not show. Longer content is never cut. Body text is bounded
//! only by the size of the file.

use crate::model::{
    Auth, Body, BodyField, Collection, Environment, FieldValue, Folder, Request, Row, SecretValue,
    Variable, VariableValue,
};

/// Bytes of a URL.
pub const MAX_URL: usize = 64 * 1024;
/// Bytes of a name: of a header, parameter, field, variable, method or auth setting.
pub const MAX_FIELD: usize = 16 * 1024;
/// Bytes of a value: of a header, parameter, field, variable or secret field.
pub const MAX_VALUE: usize = 1024 * 1024;
/// Headers, parameters, body fields or captures of one file.
pub const MAX_ROWS: usize = 1_000;
/// Variables of one file: the 2,000 an import reads for one level, and the 10,000 credentials it
/// may move into secret variables of the collection.
pub const MAX_VARIABLES: usize = 12_000;

/// What is above a limit. It names the part, never its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is over the limit of TinyToys")]
pub struct Over(pub &'static str);

fn text(value: &str, max: usize, what: &'static str) -> Result<(), Over> {
    if value.len() > max {
        Err(Over(what))
    } else {
        Ok(())
    }
}

fn count(length: usize, max: usize, what: &'static str) -> Result<(), Over> {
    if length > max {
        Err(Over(what))
    } else {
        Ok(())
    }
}

fn rows(list: &[Row]) -> Result<(), Over> {
    count(list.len(), MAX_ROWS, "the number of rows")?;
    list.iter().try_for_each(|row| {
        text(&row.name, MAX_FIELD, "a name")?;
        text(&row.value, MAX_VALUE, "a value")
    })
}

fn variables(list: &[Variable]) -> Result<(), Over> {
    count(list.len(), MAX_VARIABLES, "the number of variables")?;
    list.iter().try_for_each(|variable| {
        text(&variable.name, MAX_FIELD, "a variable name")?;
        match &variable.value {
            VariableValue::Plain(value) => text(value, MAX_VALUE, "a variable value"),
            VariableValue::Secret => Ok(()),
        }
    })
}

fn secret(value: &SecretValue) -> Result<(), Over> {
    match value {
        SecretValue::Template(value) => text(value, MAX_VALUE, "a value of the sign-in"),
        SecretValue::Stored(_) => Ok(()),
    }
}

fn auth(auth: &Auth) -> Result<(), Over> {
    let field = |value: &str| text(value, MAX_FIELD, "a field of the sign-in");
    let url = |value: &str| text(value, MAX_URL, "a URL of the sign-in");
    match auth {
        Auth::Inherit | Auth::None | Auth::ClientCert => Ok(()),
        Auth::Basic {
            user_name,
            password,
        }
        | Auth::Digest {
            user_name,
            password,
        } => field(user_name).and_then(|()| secret(password)),
        Auth::Bearer { token } => secret(token),
        Auth::ApiKey { name, value, .. } => field(name).and_then(|()| secret(value)),
        Auth::OAuth2(oauth) => {
            url(&oauth.authorization_url)?;
            url(&oauth.token_url)?;
            field(&oauth.client_id)?;
            text(&oauth.scope, MAX_VALUE, "the scope")?;
            secret(&oauth.client_secret)
        }
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        } => {
            field(region)?;
            field(service)?;
            secret(access_key)?;
            secret(secret_key)?;
            secret(session_token)
        }
    }
}

fn fields(list: &[BodyField]) -> Result<(), Over> {
    count(list.len(), MAX_ROWS, "the number of body fields")?;
    list.iter().try_for_each(|field| {
        text(&field.name, MAX_FIELD, "a field name")?;
        content_type(field.content_type.as_deref())?;
        match &field.value {
            FieldValue::Text(value) => text(value, MAX_VALUE, "a field value"),
            FieldValue::File(path) => text(path, MAX_FIELD, "a file path"),
        }
    })
}

fn content_type(value: Option<&str>) -> Result<(), Over> {
    text(value.unwrap_or_default(), MAX_FIELD, "a content type")
}

fn body(body: &Body) -> Result<(), Over> {
    match body {
        Body::None | Body::Graphql { .. } => Ok(()),
        Body::Json(typed) | Body::Text(typed) | Body::Xml(typed) => {
            content_type(typed.content_type.as_deref())
        }
        Body::Form(list) | Body::Multipart(list) => fields(list),
        Body::File {
            file,
            content_type: kind,
        } => {
            text(file, MAX_FIELD, "a file path")?;
            content_type(kind.as_deref())
        }
    }
}

/// Also for a request that comes from elsewhere than a file, such as a stored tab.
pub fn check_request(request: &Request) -> Result<(), Over> {
    text(&request.name, MAX_FIELD, "the name")?;
    text(&request.method, MAX_FIELD, "the method")?;
    text(&request.url, MAX_URL, "the URL")?;
    text(&request.description, MAX_VALUE, "the description")?;
    // Each parameter is a row of the table, those in the URL too.
    let in_url = request
        .url
        .split_once('?')
        .map_or(0, |(_, query)| query.split('&').count());
    count(
        in_url + request.params.len(),
        MAX_ROWS,
        "the number of parameters",
    )?;
    count(
        request.skip_headers.len(),
        MAX_ROWS,
        "the number of unchecked headers",
    )?;
    request
        .skip_headers
        .iter()
        .try_for_each(|name| text(name, MAX_FIELD, "a header name"))?;
    rows(&request.params)?;
    rows(&request.headers)?;
    auth(&request.auth)?;
    body(&request.body)?;
    count(request.captures.len(), MAX_ROWS, "the number of captures")?;
    request.captures.iter().try_for_each(|capture| {
        text(&capture.path, MAX_FIELD, "a capture path")?;
        text(&capture.variable, MAX_FIELD, "a variable name")
    })
}

pub fn check_collection(collection: &Collection) -> Result<(), Over> {
    text(&collection.id, MAX_FIELD, "the id")?;
    text(&collection.name, MAX_FIELD, "the name")?;
    auth(&collection.auth)?;
    rows(&collection.headers)?;
    variables(&collection.variables)
}

pub fn check_folder(folder: &Folder) -> Result<(), Over> {
    text(&folder.name, MAX_FIELD, "the name")?;
    auth(&folder.auth)?;
    rows(&folder.headers)?;
    variables(&folder.variables)
}

pub fn check_environment(environment: &Environment) -> Result<(), Over> {
    text(&environment.name, MAX_FIELD, "the name")?;
    variables(&environment.variables)
}
