use super::*;
use crate::model::FieldValue;

pub(super) const YAML: &str = r##"openapi: 3.2.0
info: {title: Pets, version: "1"}
servers:
  - url: https://{region}.example.com/v1/
    variables: {region: {default: eu}}
security: [{bearer: []}]
components:
  securitySchemes:
    bearer: {type: http, scheme: bearer}
    key: {type: apiKey, in: header, name: X-Key}
    code:
      type: oauth2
      flows:
        authorizationCode: {authorizationUrl: "https://example.com/a", tokenUrl: "https://example.com/t", scopes: {}}
  schemas:
    Pet:
      type: object
      properties:
        name: {type: string, example: Rex}
        parent: {$ref: "#/components/schemas/Pet"}
        tags: {type: array, items: {type: integer}}
  parameters:
    Limit: {name: limit, in: query, schema: {type: integer, default: 20}}
paths:
  /pets/{id}:
    parameters:
      - {name: id, in: path, required: true}
    get:
      tags: [pets]
      summary: Get pet
      security: [{key: []}]
      parameters:
        - {$ref: "#/components/parameters/Limit"}
        - {name: q, in: query, required: true}
        - {name: X-Trace, in: header}
        - {name: sid, in: cookie}
        - {$ref: "other.yaml#/x"}
      responses: {200: {description: ok}}
    post:
      summary: Make pet
      security: [{code: [read, write]}]
      callbacks: {x: {}}
      requestBody:
        content:
          application/json:
            schema: {$ref: "#/components/schemas/Pet"}
  /upload:
    post:
      requestBody:
        content:
          multipart/form-data:
            schema:
              type: object
              properties:
                file: {type: string, format: binary}
                note: {type: string}
    query: {summary: Ask}
    additionalOperations:
      LINK: {summary: Link it}
webhooks: {}
"##;

#[test]
fn operations_parameters_bodies_and_security_map() {
    let bundle = openapi::import(YAML.as_bytes(), SEED).expect("imports");
    assert_eq!(bundle.collection.name, "Pets");
    assert_eq!(
        bundle.collection.variables[0].value,
        VariableValue::Plain("https://eu.example.com/v1".to_owned())
    );
    assert!(matches!(&bundle.collection.auth,
        Auth::Bearer { token: SecretValue::Template(t) } if t == "{{token}}"));
    assert_eq!(bundle.requests().len(), 5);

    let get = request(&bundle, "Get pet");
    assert_eq!(get.url, "{{baseUrl}}/pets/{{id}}?q={{q}}");
    assert_eq!(get.params[0].name, "limit");
    assert_eq!(get.params[0].value, "20");
    assert!(!get.params[0].enabled);
    assert!(!get.headers[0].enabled);
    assert!(matches!(&get.auth, Auth::ApiKey { name, .. } if name == "X-Key"));

    let make = request(&bundle, "Make pet");
    assert!(matches!(&make.auth, Auth::OAuth2(o) if o.scope == "read write"));
    let Body::Json(body) = &make.body else {
        panic!("json");
    };
    assert!(body.text.contains("Rex"));
    assert!(body.text.len() < 16 * 1024);

    assert!(
        matches!(&request(&bundle, "POST /upload").body, Body::Multipart(f)
        if f.iter().any(|f| f.value == FieldValue::File(String::new())))
    );
    assert_eq!(request(&bundle, "Ask").method, "QUERY");
    assert_eq!(request(&bundle, "Link it").method, "LINK");
    assert!(
        bundle
            .items
            .iter()
            .any(|i| matches!(i, Item::Folder(f) if f.folder.name == "pets"))
    );
    for part in ["another file", "cookie parameter", "callbacks", "webhooks"] {
        assert!(reported(&bundle, part), "{part}");
    }
    assert!(!bundle.report.scripts);
    written(&bundle);
}

#[test]
fn json_is_read_too_and_swagger_is_named() {
    let json = br#"{"openapi": "3.0.3", "info": {"title": "J"},
        "paths": {"/a": {"get": {}}}}"#;
    let bundle = openapi::import(json, SEED).expect("imports");
    assert_eq!(bundle.requests()[0].1.name, "GET /a");
    assert!(reported(&bundle, "no server"));
    for swagger in [&br#"{"swagger": "2.0"}"#[..], b"swagger: '2.0'\n"] {
        assert_eq!(
            openapi::import(swagger, SEED).map(|_| ()),
            Err(ImportError::Swagger2)
        );
    }
}

#[test]
fn reference_cycles_and_wide_schemas_end() {
    let mut properties = String::new();
    for n in 0..30 {
        properties.push_str(&format!(
            "        p{n}: {{$ref: \"#/components/schemas/A\"}}\n"
        ));
    }
    let text = format!(
        "openapi: 3.0.0\ncomponents:\n  schemas:\n    Loop: {{$ref: \"#/components/schemas/Loop\"}}\n    A:\n      properties:\n{properties}paths:\n  /a:\n    post:\n      requestBody:\n        content:\n          application/json:\n            schema: {{$ref: \"#/components/schemas/A\"}}\n  /b:\n    $ref: \"#/components/schemas/Loop\"\n  /c:\n    post:\n      requestBody: {{$ref: \"#/components/schemas/Loop\"}}\n"
    );
    let bundle = openapi::import(text.as_bytes(), SEED).expect("imports");
    assert!(reported(&bundle, "circle"));
    let Body::Json(body) = &request(&bundle, "POST /a").body else {
        panic!("json");
    };
    assert!(
        body.text.len() < 1024 * 1024,
        "{} {}",
        body.text.len(),
        &body.text[..600]
    );
}
