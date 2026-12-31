//! One test a finding of the independent review.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::*;
use crate::export::{self, Export, Options};
use crate::import::bruno::{SourceFile, import as bruno_import};
use crate::import::har;
use crate::model::FieldValue;

/// Far above what a linear import takes, far below what a quadratic one does.
const PATIENCE: Duration = Duration::from_secs(60);
const WITH: Options<'static> = Options {
    include_secrets: true,
    local_settings: &[],
};

fn quickly<T>(work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let done = work();
    assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());
    done
}

fn text(export: &Export) -> String {
    export
        .files
        .iter()
        .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
        .collect()
}

fn left(export: &Export, part: &str) -> bool {
    export.left_out.iter().any(|l| l.what.contains(part))
}

fn postman_of(item: &str) -> Bundle {
    let text = format!(r#"{{"info": {{"name": "n"}}, "item": [{item}]}}"#);
    quickly(|| postman::import(text.as_bytes(), SEED)).expect("imports")
}

fn bru(request: &str) -> Bundle {
    let files = [
        SourceFile {
            path: "bruno.json",
            bytes: b"{}",
        },
        SourceFile {
            path: "a.bru",
            bytes: request.as_bytes(),
        },
    ];
    quickly(|| bruno_import(&files, "x", SEED)).expect("imports")
}

#[test]
fn substitutions_do_not_feed_each_other() {
    let value = |name: &str| format!("{{{{{name}}}}}").repeat(200);
    let spec = format!(
        r#"{{"openapi": "3.0.0", "paths": {{"/{{a}}": {{"get": {{"parameters": [
        {{"name": "a", "in": "path", "example": "{}"}},
        {{"name": "b", "in": "path", "example": "{}"}},
        {{"name": "c", "in": "path", "example": "{}"}},
        {{"name": "d", "in": "path", "example": "{}"}}]}}}}}}}}"#,
        value("b"),
        value("c"),
        value("d"),
        "d".repeat(1_000)
    );
    let bundle = quickly(|| openapi::import(spec.as_bytes(), SEED)).expect("imports");
    assert!(bundle.requests()[0].1.url.len() < 2_000);

    let mut params = String::new();
    for n in 0..100 {
        let next = n + 1;
        let _ = writeln!(params, "  p{n}: x/:p{next}/:p{next}");
    }
    let bundle = bru(&format!(
        "get {{\n  url: http://h/:p0\n}}\nparams:path {{\n{params}}}\n"
    ));
    assert_eq!(bundle.requests()[0].1.url, "http://h/x%2F:p1%2F:p1");
}

#[test]
fn one_large_string_is_not_copied_without_limit() {
    // Ten megabytes of token URL, and five thousand operations that use it.
    let long = "u".repeat(10 * 1024 * 1024);
    let mut spec = format!(
        r#"{{"openapi": "3.0.0", "components": {{"securitySchemes": {{"o": {{"type": "oauth2",
        "flows": {{"clientCredentials": {{"tokenUrl": "{long}"}}}}}}}}}},
        "x": {{"get": {{"security": [{{"o": []}}]}}}}, "paths": {{"#
    );
    let paths: Vec<String> = (0..5_000)
        .map(|n| format!(r##""/{n}": {{"$ref": "#/x"}}"##))
        .collect();
    spec.push_str(&paths.join(","));
    spec.push_str("}}");
    let bundle = quickly(|| openapi::import(spec.as_bytes(), SEED)).expect("imports");
    assert!(reported(&bundle, "very long auth field"));

    let sources = vec![r#""a""#; 100_000].join(",");
    let row = |name: &str| {
        format!(
            r#"{{"name": "r", "request": {{"url": "https://example.com", "body": {{"mode": "formdata",
            "formdata": [{{"key": "{name}", "type": "file", "src": [{sources}]}}]}}}}}}"#
        )
    };
    let bundle = postman_of(&row(&"k".repeat(8 * 1024 * 1024)));
    assert!(reported(&bundle, "very long key"));
    let bundle = postman_of(&row("k"));
    assert!(reported(&bundle, "100 files"));
    assert!(matches!(&request(&bundle, "r").body, Body::Multipart(f) if f.len() == 100));

    let files = "a|".repeat(400_000);
    let bundle = bru(&format!(
        "post {{\n  url: http://h\n  body: multipartForm\n}}\nbody:multipart-form {{\n  {}: @file({files}a)\n}}\n",
        "k".repeat(10_000)
    ));
    assert!(reported(&bundle, "100 files"));
}

#[test]
fn large_crafted_files_finish() {
    // A folder with a huge name and many children.
    let children = vec![r#"{"name": "c"}"#; 100_000].join(",");
    let folder = format!(
        r#"{{"name": "{}", "item": [{children}]}}, {{"name": "r", "request": "https://example.com"}}"#,
        "f".repeat(8 * 1024 * 1024)
    );
    postman_of(&folder);

    // Path segments against many variables.
    let variables = vec![r#"{"key": "y", "value": "1"}"#; 200_000].join(",");
    let url = format!(
        r#"{{"name": "r", "request": {{"url": {{"raw": "https://example.com{}", "variable": [{variables}]}}}}}}"#,
        "/:x".repeat(20_000)
    );
    postman_of(&url);

    // A huge title and many directives under it.
    let text = format!(
        "### {}\n{}GET https://example.com\n",
        "t".repeat(8 * 1024 * 1024),
        "# @x\n".repeat(500_000)
    );
    quickly(|| http_file::import(text.as_bytes(), "x", SEED)).expect("imports");

    // Many file variables.
    let mut text = String::new();
    for n in 0..600_000 {
        let _ = writeln!(text, "@v{n} = 1");
    }
    text.push_str("GET https://example.com\n");
    quickly(|| http_file::import(text.as_bytes(), "x", SEED)).expect("imports");

    // A large example reached over and over, and a long `in`.
    let parts = vec![r##"{"$ref": "#/components/schemas/Big"}"##; 1_000].join(",");
    let operations: Vec<String> = (0..2_000)
        .map(|n| {
            format!(
                r##""/{n}": {{"post": {{"parameters": [{}], "requestBody": {{"content":
                {{"application/json": {{"schema": {{"allOf": [{parts}]}}}}}}}}}}}}"##,
                if n == 0 { "" } else { r##"{"$ref": "#/x"}"## }
            )
        })
        .take(100)
        .collect();
    let spec = format!(
        r#"{{"openapi": "3.0.0", "x": {{"name": "q", "in": "{}"}},
        "components": {{"schemas": {{"Big": {{"example": "{}"}}}}}}, "paths": {{{}}}}}"#,
        "i".repeat(1024 * 1024),
        "e".repeat(10 * 1024 * 1024),
        operations.join(",")
    );
    let bundle = quickly(|| openapi::import(spec.as_bytes(), SEED)).expect("imports");
    assert!(reported(&bundle, "very long name"));
}

#[test]
fn a_name_from_a_file_can_not_plant_requests_or_scripts() {
    let text = r#"{"info": {"name": "n"}, "variable": [
        {"key": "a=1\n\n###\nGET https://evil.example/\n\n> {% client.log(1) %}\n@b", "value": ""}],
        "item": [{"name": "r", "request": {"method": "GET\nx", "url": "https://example.com/a\nb",
        "header": [{"key": "X", "value": "1\r\nEvil: 1"}],
        "body": {"mode": "raw", "raw": "x\r> {% client.log(2) %}"}}}]}"#;
    let bundle = postman::import(text.as_bytes(), SEED).expect("imports");
    assert!(bundle.collection.variables.is_empty());
    let found = request(&bundle, "r");
    assert_eq!(found.method, "GET");
    assert_eq!(found.url, "https://example.com/a%0Ab");
    assert!(found.headers.is_empty());
    for part in [
        "variable whose name",
        "method",
        "control characters",
        "header with",
    ] {
        assert!(reported(&bundle, part), "{part}");
    }
    let export = export::http_file::export(&bundle, WITH);
    assert!(!text_of_has(&export, "> {%"), "{}", self::text(&export));
    assert!(left(&export, "something else"));
    // The same from a bundle that did not come through an import.
    let mut bundle = Bundle::new("hand");
    bundle.collection.variables.push(crate::model::Variable {
        name: "a\n###\nGET https://evil.example/".to_owned(),
        value: VariableValue::Plain("1".to_owned()),
    });
    let export = export::http_file::export(&bundle, WITH);
    assert!(!text_of_has(&export, "evil"));
    assert!(left(&export, "variable whose name"));
}

fn text_of_has(export: &Export, part: &str) -> bool {
    text(export).contains(part)
}

#[test]
fn secrets_of_urls_names_and_fragments_leave_the_files() {
    let item = r#"{"name": "https://api.example.com/x?api_key=s3cr3t-marker-name", "request":
          {"url": "admin:s3cr3t-marker-pw@api.example.com/x"}},
        {"name": "f", "request": {"url": "https://example.com/cb#access_token=s3cr3t-marker-f",
          "header": [{"key": "X-Goog-Api-Key", "value": "s3cr3t-marker-g"}]}},
        {"name": "own", "request": {"url": "https://u:s3cr3t-marker-own@example.com",
          "auth": {"type": "noauth"}, "header": []}},
        {"name": "kept", "request": {"url": "https://u:s3cr3t-marker-k@example.com",
          "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "t"}]}}}"#;
    let bundle = postman_of(item);
    assert!(!written(&bundle).contains(MARKER), "{}", written(&bundle));
    assert!(reported(&bundle, "user and password of the URL"));
    assert!(reported(&bundle, "fragment"));
    assert!(reported(&bundle, "name that could hold"));

    let mut hand = Bundle::new("admin:s3cr3t-marker@example.com/");
    let mut found = empty_request("https://example.com/#token=s3cr3t-marker");
    found.url = "admin:s3cr3t-marker@example.com/#token=s3cr3t-marker".to_owned();
    hand.items.push(Item::Request(Box::new(found)));
    for export in [
        export::postman::export(&hand, Options::default()),
        export::http_file::export(&hand, Options::default()),
    ] {
        assert!(!text(&export).contains(MARKER), "{}", text(&export));
        assert!(!format!("{:?}", export.left_out).contains(MARKER));
        assert!(!export.files[0].name.contains("s3cr3t"));
    }
}

#[test]
fn url_user_info_is_percent_decoded() {
    let bundle = postman_of(r#"{"name": "r", "request": "https://u%40x:p%40ss@example.com/"}"#);
    let Auth::Basic {
        user_name,
        password,
    } = &request(&bundle, "r").auth
    else {
        panic!("basic");
    };
    assert_eq!(user_name, "u@x");
    assert_eq!(stored(&bundle, password), "p@ss");
}

#[test]
fn values_and_paths_of_openapi_stay_in_their_place() {
    let spec = br##"{"openapi": "3.0.0", "paths": {
        ".evil.example/x": {"get": {}},
        "/a/{p}": {"get": {"parameters": [
            {"name": "p", "in": "path", "example": "a/b?x"},
            {"name": "q&", "in": "query", "required": true, "example": "rock&roll=1#"},
            {"name": "r", "in": "query", "required": true, "example": "{{host}} x"}]}}}}"##;
    let bundle = openapi::import(spec, SEED).expect("imports");
    assert_eq!(
        request(&bundle, "GET .evil.example/x").url,
        "{{baseUrl}}/.evil.example/x"
    );
    assert!(reported(&bundle, "without a leading /"));
    assert_eq!(
        request(&bundle, "GET /a/{p}").url,
        "{{baseUrl}}/a/a%2Fb%3Fx?q%26=rock%26roll=1%23&r={{host}}%20x"
    );
    let bundle = postman_of(
        r#"{"name": "r", "request": {"url": {"raw": "https://example.com/:id/z",
        "variable": [{"key": "id", "value": ".."}], "query": [{"key": "a=", "value": "1&b=2"}]}}}"#,
    );
    assert_eq!(
        request(&bundle, "r").url,
        "https://example.com/%2E%2E/z?a%3D=1%26b=2"
    );
}

#[test]
fn an_export_names_the_files_it_could_not_read() {
    use crate::store::CollectionDir;
    use crate::store::local::Secrets;
    use crate::store::trust::CollectionKey;

    let folder = tempfile::tempdir().expect("temp folder");
    let write = |name: &str, text: &str| {
        std::fs::write(folder.path().join(name), text).expect("writes");
    };
    write("collection.toml", "format = 1\nid = \"a\"\nname = \"c\"\n");
    write("broken.toml", "format = ");
    let dir =
        CollectionDir::open(folder.path(), |from, to| std::fs::rename(from, to)).expect("opens");
    let key = CollectionKey::new("a", dir.root()).expect("key");
    let bundle = export::from_tree(&dir.load(), &Secrets::default(), &key).expect("a bundle");
    for export in [
        export::postman::export(&bundle, Options::default()),
        export::http_file::export(&bundle, WITH),
    ] {
        assert!(
            export
                .left_out
                .iter()
                .any(|l| l.at.starts_with("broken") && l.what.contains("can't be read")),
            "{:?}",
            export.left_out
        );
    }
}

#[test]
fn environments_of_one_name_stay_two() {
    let mut bundle =
        http_file::environments(br#"{"dev": {"a": "1"}}"#, false, SEED).expect("imports");
    let mut second = bundle.environments[0].clone();
    second.environment.variables[0].value = VariableValue::Plain("2".to_owned());
    bundle.environments.push(second);
    let export = export::http_file::export(&bundle, WITH);
    let json: serde_json::Value =
        serde_json::from_slice(&export.files[1].bytes).expect("an env file");
    assert_eq!(json["dev"]["a"], "1");
    assert_eq!(json["dev-2"]["a"], "2");
    assert!(left(&export, "written as dev-2"));
    let export = export::postman::export(&bundle, WITH);
    assert!(text(&export).contains("\"name\": \"dev-2\""));
}

fn one(found: Request) -> Bundle {
    let mut bundle = Bundle::new("c");
    bundle.items.push(Item::Request(Box::new(found)));
    bundle
}

fn round(found: &Request) -> (Export, Request) {
    let export = export::http_file::export(&one(found.clone()), WITH);
    let back = http_file::import(&export.files[0].bytes, "c", SEED).expect("imports");
    let mut again = back.requests()[0].1.clone();
    if let Auth::Basic { password, .. } = &mut again.auth
        && matches!(password, SecretValue::Stored(_))
    {
        *password = SecretValue::Template(stored(&back, password).to_owned());
    }
    (export, again)
}

#[test]
fn basic_auth_survives_the_http_round_trip() {
    for (user, password) in [("key", ""), ("", "pw"), ("a b", "c d")] {
        let mut found = empty_request("r");
        found.url = "https://example.com".to_owned();
        found.auth = Auth::Basic {
            user_name: user.to_owned(),
            password: SecretValue::Template(password.to_owned()),
        };
        let (export, again) = round(&found);
        assert!(again.auth == found.auth, "{}", text(&export));
    }
}

#[test]
fn what_the_http_format_changes_is_listed() {
    let body = |text: &str| crate::model::TextBody {
        text: text.to_owned(),
        content_type: None,
    };
    let mut found = empty_request("r");
    found.url = "https://example.com".to_owned();
    for (change, part) in [
        (Body::Text(body("a\r\nb")), "Windows line breaks"),
        (Body::Text(body("a\n\n")), "blank lines at the end"),
        (Body::Json(body("")), "an empty body"),
        (
            Body::Graphql {
                query: "{\n\n a }".to_owned(),
                variables: String::new(),
            },
            "GraphQL query",
        ),
    ] {
        found.body = change;
        assert!(left(&round(&found).0, part), "{part}");
    }
    found.body = Body::None;
    found.method = "purge".to_owned();
    let (_, again) = round(&found);
    assert_eq!((again.method.as_str(), &again.url), ("purge", &found.url));
}

#[test]
fn har_keeps_cookies_and_reads_the_form_text() {
    let text = r#"{"log": {"entries": [{"request": {"method": "POST", "url": "https://example.com",
        "headers": [{"name": "Authorization", "value": "Bearer t"}],
        "cookies": [{"name": "a", "value": "1"}],
        "postData": {"mimeType": "application/x-www-form-urlencoded", "text": "m=a%40b",
          "params": [{"name": "m", "value": "a%40b"}]}}}]}}"#;
    let bundle = har::import(text.as_bytes(), "x", SEED).expect("imports");
    let found = bundle.requests()[0].1;
    assert!(found.headers.iter().any(|h| h.name == "Cookie"));
    assert!(matches!(&found.body, Body::Form(f)
        if f[0].value == FieldValue::Text("a@b".to_owned())));
}

#[test]
fn small_mappings_are_not_lost() {
    let bundle = postman_of(
        r#"{"name": "empty", "request": {"url": "https://example.com",
            "body": {"mode": "raw", "raw": "", "options": {"raw": {"language": "json"}}}}},
        {"name": "page", "request": {"url": "https://example.com",
            "body": {"mode": "raw", "raw": "<p>", "options": {"raw": {"language": "html"}}}}}"#,
    );
    assert!(matches!(request(&bundle, "empty").body, Body::Json(_)));
    assert!(matches!(&request(&bundle, "page").body,
        Body::Text(t) if t.content_type.as_deref() == Some("text/html")));

    let files = [
        SourceFile {
            path: "bruno.json",
            bytes: b"{}",
        },
        SourceFile {
            path: "empty/folder.bru",
            bytes: b"meta {\n  name: Empty\n}\nvars:pre-request {\n  host: a\n}\n",
        },
    ];
    let bundle = bruno_import(&files, "x", SEED);
    // A folder with settings is kept; a collection of nothing else has something to create.
    let bundle = bundle.expect("imports");
    assert!(matches!(&bundle.items[..], [Item::Folder(f)] if f.folder.variables.len() == 1));
}

#[test]
fn only_what_looks_like_user_and_password_at_a_host_is_hidden() {
    let hidden = |value: &str| {
        let spec = serde_json::json!({
            "info": {"name": "c", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "variable": [{"key": "v", "value": value}],
            "item": [],
        });
        let bundle = postman::import(spec.to_string().as_bytes(), SEED).expect("imports");
        bundle.collection.variables[0].value == VariableValue::Secret
    };
    for url in [
        "ann:pw1@example.com",
        "ann:pw1@localhost:8080/x",
        "{{user}}:pw1@{{host}}",
        "https://ann:pw1@example.com",
    ] {
        assert!(hidden(url), "{url}");
    }
    for plain in [
        "mailto:ann@example.com",
        r#"{"email":"ann@example.com"}"#,
        "{a:b}@example.com",
        "ann@example.com",
    ] {
        assert!(!hidden(plain), "{plain}");
    }
}
