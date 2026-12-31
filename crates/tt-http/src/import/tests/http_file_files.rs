use super::*;
use crate::model::{FieldValue, HttpVersion};

pub(super) const FILE: &str = "# A shop\n\
@host = example.com\n\
@token = s3cr3t-marker-var\n\
\n\
### List books\n\
# @no-redirect\n\
# @no-log\n\
GET https://{{host}}/books\n\
    ?page=1\n\
    &q=a HTTP/1.1\n\
Accept: application/json\n\
Authorization: Bearer s3cr3t-marker-bearer\n\
\n\
> {%\n\
client.global.set(\"a\", 1);\n\
%}\n\
\n\
###\n\
# @name make\n\
POST https://example.com/books\n\
Content-Type: application/json\n\
Authorization: Basic ann s3cr3t-marker-basic\n\
\n\
{\"title\": \"{{login.response.body.$.title}}\"}\n\
\n\
> ./handler.js\n\
\n\
### Form\n\
POST https://example.com/f\n\
Content-Type: application/x-www-form-urlencoded\n\
\n\
a=1+2&\n\
password=s3cr3t-marker-form\n\
### Upload\n\
POST https://example.com/u\n\
Content-Type: multipart/form-data; boundary=XX\n\
\n\
--XX\n\
Content-Disposition: form-data; name=\"note\"\n\
\n\
line one\n\
line two\n\
--XX\n\
Content-Disposition: form-data; name=\"pic\"; filename=\"a.png\"\n\
Content-Type: image/png\n\
\n\
< ./a.png\n\
--XX--\n\
### Send file\n\
PUT https://example.com/s\n\
\n\
< body.json\n\
### Graph\n\
GRAPHQL https://example.com/g\n\
\n\
query { a }\n\
\n\
{\"v\": 1}\n";

#[test]
fn a_file_maps_requests_bodies_and_variables() {
    let bundle = http_file::import(FILE.as_bytes(), "shop", SEED).expect("imports");
    assert_eq!(bundle.requests().len(), 6);
    let list = request(&bundle, "List books");
    assert_eq!(list.url, "https://{{host}}/books?page=1&q=a");
    assert_eq!(list.settings.follow_redirects, Some(false));
    assert_eq!(list.settings.http_version, HttpVersion::Http11);
    assert!(matches!(list.auth, Auth::Bearer { .. }));
    assert_eq!(list.headers.len(), 1);

    let make = request(&bundle, "make");
    assert!(matches!(&make.auth, Auth::Basic { user_name, .. } if user_name == "ann"));
    assert!(matches!(&make.body, Body::Json(b) if !b.text.contains("handler")));

    assert!(matches!(&request(&bundle, "Form").body, Body::Form(f)
        if f[0].value == FieldValue::Text("1 2".to_owned())
            && f[1].value == FieldValue::Text("{{password}}".to_owned())));
    assert!(
        matches!(&request(&bundle, "Upload").body, Body::Multipart(f)
        if f[0].value == FieldValue::Text("line one\nline two".to_owned())
            && f[1].value == FieldValue::File("a.png".to_owned())
            && f[1].content_type.as_deref() == Some("image/png"))
    );
    assert!(matches!(&request(&bundle, "Send file").body,
        Body::File { file, .. } if file == "body.json"));
    assert!(matches!(&request(&bundle, "Graph").body,
        Body::Graphql { variables, .. } if variables == "{\"v\": 1}"));
    assert_eq!(request(&bundle, "Graph").method, "POST");

    assert!(bundle.report.scripts);
    for part in ["response handler", "@no-log", "another request's answer"] {
        assert!(reported(&bundle, part), "{part}");
    }
    assert!(!written(&bundle).contains(MARKER));
}

#[test]
fn environment_files_become_environments() {
    let public = br#"{"dev": {"host": "example.com", "port": 8080, "deep": {"a": 1}}}"#;
    let bundle = http_file::environments(public, false, SEED).expect("imports");
    assert_eq!(bundle.environments[0].environment.variables.len(), 2);
    assert!(reported(&bundle, "not text"));

    let private = br#"{"dev": {"key": "s3cr3t-marker"}}"#;
    let bundle = http_file::environments(private, true, SEED).expect("imports");
    assert_eq!(bundle.environments[0].secrets.len(), 1);
    assert!(!written(&bundle).contains(MARKER));
}

#[test]
fn a_file_without_requests_is_empty() {
    for text in ["", "# only a comment\n", "###\n###\n", "@a = 1\n"] {
        assert_eq!(
            http_file::import(text.as_bytes(), "x", SEED).map(|_| ()),
            Err(ImportError::Empty)
        );
    }
}
