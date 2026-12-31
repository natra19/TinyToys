use super::*;
use crate::import::bruno::{SourceFile, import};
use crate::model::{CaptureSource, FieldValue};

fn files<'a>(list: &[(&'a str, &'a str)]) -> Vec<SourceFile<'a>> {
    list.iter()
        .map(|&(path, text)| SourceFile {
            path,
            bytes: text.as_bytes(),
        })
        .collect()
}

pub(super) const BRU: [(&str, &str); 7] = [
    ("bruno.json", r#"{"name": "Shop", "version": "1"}"#),
    (
        "collection.bru",
        "auth {\n  mode: bearer\n}\n\nauth:bearer {\n  token: s3cr3t-marker-c\n}\n\nvars:pre-request {\n  host: example.com\n}\n",
    ),
    ("books/folder.bru", "meta {\n  name: Books\n  seq: 1\n}\n"),
    (
        "books/make.bru",
        "meta {\n  name: Make\n  type: http\n  seq: 2\n}\n\npost {\n  url: https://{{host}}/books/:id?a=1\n  body: json\n  auth: basic\n}\n\nparams:query {\n  a: 1\n  ~b: 2\n}\n\nparams:path {\n  id: 7\n}\n\nheaders {\n  Accept: */*\n  ~X-Off: 1\n}\n\nauth:basic {\n  username: ann\n  password: s3cr3t-marker-p\n}\n\nbody:json {\n  {\n    \"t\": 1\n  }\n}\n\nvars:post-response {\n  token: res.body.data[0]['t-k']\n  code: res.status\n  kind: res.headers['content-type']\n  bad: res.body.a.length > 1\n}\n\nassert {\n  res.status: eq 200\n}\n\nscript:pre-request {\n  bru.setVar(\"a\", 1);\n}\n",
    ),
    (
        "books/list.bru",
        "meta {\n  name: List\n  type: http\n  seq: 1\n}\n\nget {\n  url: https://example.com\n  body: multipartForm\n  auth: inherit\n}\n\nbody:multipart-form {\n  f: @file(a.png) @contentType(image/png)\n  t: '''\n    two\n    lines\n  '''\n}\n\ntests {\n  test(\"x\");\n}\n",
    ),
    (
        "environments/local.bru",
        "vars {\n  port: 80\n  ~old: 1\n}\nvars:secret [\n  apiKey,\n  other\n]\n",
    ),
    (
        "../escape.bru",
        "meta {\n  name: Escape\n}\nget {\n  url: https://example.com\n}\n",
    ),
];

#[test]
fn a_bru_folder_maps() {
    let bundle = import(&files(&BRU), "folder", SEED).expect("imports");
    assert_eq!(bundle.collection.name, "Shop");
    assert!(matches!(bundle.collection.auth, Auth::Bearer { .. }));
    let requests = bundle.requests();
    let names: Vec<&str> = requests.iter().map(|r| r.1.name.as_str()).collect();
    assert_eq!(names, ["List", "Make"]);
    assert_eq!(requests[0].0[0].folder.name, "Books");

    let make = request(&bundle, "Make");
    assert_eq!(make.method, "POST");
    assert_eq!(make.url, "https://{{host}}/books/7?a=1");
    assert_eq!(make.params.len(), 1);
    assert!(!make.headers[1].enabled);
    assert!(matches!(&make.body, Body::Json(b) if b.text == "{\n  \"t\": 1\n}"));
    assert_eq!(make.captures.len(), 3);
    assert_eq!(make.captures[0].path, "$.data[0][\"t-k\"]");
    assert!(make.captures[0].secret);
    assert_eq!(make.captures[1].from, CaptureSource::Status);
    assert_eq!(make.captures[2].path, "content-type");

    assert!(matches!(&request(&bundle, "List").body, Body::Multipart(f)
        if f[0].value == FieldValue::File("a.png".to_owned())
            && f[0].content_type.as_deref() == Some("image/png")
            && f[1].value == FieldValue::Text("two\nlines".to_owned())));

    let environment = &bundle.environments[0].environment;
    assert_eq!(environment.name, "local");
    assert_eq!(environment.variables.len(), 3);
    assert_eq!(environment.variables[1].value, VariableValue::Secret);
    assert!(bundle.report.scripts);
    for part in [
        "assertions",
        "tests",
        "another expression",
        "disabled variable",
    ] {
        assert!(reported(&bundle, part), "{part}");
    }
    assert!(!written(&bundle).contains(MARKER));
}

pub(super) const YML: [(&str, &str); 4] = [
    (
        "opencollection.yml",
        "opencollection: 1.0.0\ninfo:\n  name: Yml\nrequest:\n  variables:\n    - name: host\n      value: example.com\n  auth:\n    type: apikey\n    key: X-Key\n    value: s3cr3t-marker-k\n    placement: header\n",
    ),
    (
        "f/folder.yml",
        "info:\n  name: Folder\n  type: folder\n  seq: 1\n",
    ),
    (
        "f/one.yml",
        "info:\n  name: One\n  type: http\n  seq: 1\nhttp:\n  method: post\n  url: https://{{host}}/a/:id\n  params:\n    - name: id\n      value: \"\"\n      type: path\n    - name: q\n      value: \"1\"\n      type: query\n      disabled: true\n  body:\n    type: form-urlencoded\n    data:\n      - name: a\n        value: b\n  auth:\n    type: oauth2\n    flow: client_credentials\n    accessTokenUrl: https://example.com/t\n    credentials:\n      clientId: app\n      clientSecret: s3cr3t-marker-s\n      placement: body\nruntime:\n  scripts:\n    - type: before-request\n      code: run()\n  actions:\n    - type: set-variable\n      phase: after-response\n      selector:\n        expression: res.body.id\n        method: jsonq\n      variable:\n        name: id\nsettings:\n  followRedirects: false\n  timeout: 5000\ndocs: Words\n",
    ),
    (
        "environments/dev.yml",
        "name: dev\nvariables:\n  - name: port\n    value: \"80\"\n  - name: key\n    secret: true\n",
    ),
];

#[test]
fn an_opencollection_folder_maps() {
    let bundle = import(&files(&YML), "folder", SEED).expect("imports");
    assert_eq!(bundle.collection.name, "Yml");
    assert!(matches!(bundle.collection.auth, Auth::ApiKey { .. }));
    let one = request(&bundle, "One");
    assert_eq!(one.url, "https://{{host}}/a/{{id}}");
    assert_eq!(one.params.len(), 1);
    assert!(matches!(&one.auth, Auth::OAuth2(o) if o.client_id == "app"));
    assert!(matches!(&one.body, Body::Form(f) if f.len() == 1));
    assert_eq!(one.captures[0].path, "$.id");
    assert_eq!(one.settings.timeout_ms, Some(5000));
    assert_eq!(one.settings.follow_redirects, Some(false));
    assert_eq!(one.description, "Words");
    assert_eq!(bundle.environments[0].environment.variables.len(), 2);
    assert!(bundle.report.scripts);
    assert!(!written(&bundle).contains(MARKER));
}

#[test]
fn another_folder_is_refused_and_limits_hold() {
    let other = files(&[("readme.md", "hello")]);
    assert!(matches!(
        import(&other, "x", SEED),
        Err(ImportError::NotThisFormat(_))
    ));
    let many = vec![("a.bru", ""); 20_001];
    assert_eq!(
        import(&files(&many), "x", SEED).map(|_| ()),
        Err(ImportError::TooMany)
    );
}
