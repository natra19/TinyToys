use super::*;
use crate::model::{ApiKeyPlacement, FieldValue, OAuthGrant};

pub(super) const COLLECTION: &str = r#"{
 "info": {"name": "Shop", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
 "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "s3cr3t-marker-collection"}]},
 "variable": [{"key": "host", "value": "example.com"},
   {"key": "apiToken", "value": "s3cr3t-marker-var"},
   {"key": "off", "value": "x", "disabled": true}],
 "event": [{"listen": "prerequest", "script": {"exec": ["console.log('s3cr3t-marker-script')"]}}],
 "item": [
  {"name": "Books", "auth": {"type": "noauth"}, "item": [
   {"name": "List", "request": {"method": "GET", "description": {"content": "All books"},
     "url": {"raw": "https://{{host}}/books/:id?page=1&api_key=s3cr3t-marker-q&x=1",
       "query": [{"key": "page", "value": "1"}, {"key": "api_key", "value": "s3cr3t-marker-q"},
                 {"key": "debug", "value": "1", "disabled": true}],
       "variable": [{"key": "id", "value": ""}]},
     "header": [{"key": "Accept", "value": "application/json"},
                {"key": "X-Api-Key", "value": "s3cr3t-marker-header"},
                {"key": "X-Off", "value": "1", "disabled": true}]},
     "event": [{"listen": "test", "script": {"exec": ["pm.test()"]}}],
     "response": [{"name": "ok"}],
     "protocolProfileBehavior": {"followRedirects": false}},
   {"name": "Make", "request": {"method": "POST", "url": "https://example.com/books",
     "header": [{"key": "Authorization", "value": "Bearer s3cr3t-marker-bearer"}],
     "body": {"mode": "raw", "raw": "{\"a\": \"{{$guid}} {{$randomColor}}\"}", "options": {"raw": {"language": "json"}}}}}
  ]},
  {"name": "Form", "request": {"method": "POST", "url": "https://example.com/form",
    "auth": {"type": "basic", "basic": [{"key": "username", "value": "ann"}, {"key": "password", "value": "s3cr3t-marker-basic"}]},
    "body": {"mode": "urlencoded", "urlencoded": [{"key": "a", "value": "1"}, {"key": "password", "value": "s3cr3t-marker-form"}]}}},
  {"name": "Upload", "request": {"method": "POST", "url": "https://example.com/u",
    "auth": {"type": "apikey", "apikey": [{"key": "key", "value": "X-K"}, {"key": "value", "value": "s3cr3t-marker-key"}, {"key": "in", "value": "query"}]},
    "body": {"mode": "formdata", "formdata": [{"key": "f", "type": "file", "src": "pics/a.png", "contentType": "image/png"},
       {"key": "t", "type": "text", "value": "hi", "disabled": true}]}}},
  {"name": "Blob", "request": {"method": "PUT", "url": "https://user:s3cr3t-marker-url@example.com/b",
    "body": {"mode": "file", "file": {"src": "C:/data/b.bin"}}}},
  {"name": "Graph", "request": {"method": "POST", "url": "https://example.com/g",
    "auth": {"type": "awsv4", "awsv4": [{"key": "accessKey", "value": "s3cr3t-marker-ak"}, {"key": "secretKey", "value": "{{aws}}"}, {"key": "region", "value": "eu-west-1"}, {"key": "service", "value": "s3"}]},
    "body": {"mode": "graphql", "graphql": {"query": "{ a }", "variables": "{}"}}}},
  {"name": "Code", "request": {"method": "GET", "url": "https://example.com/o",
    "auth": {"type": "oauth2", "oauth2": [{"key": "grant_type", "value": "authorization_code_with_pkce"},
      {"key": "accessTokenUrl", "value": "https://example.com/token"}, {"key": "clientId", "value": "app"},
      {"key": "clientSecret", "value": "s3cr3t-marker-client"}, {"key": "redirect_uri", "value": "http://127.0.0.1:5005/callback"}]}}},
  {"name": "Old", "request": {"url": "https://example.com/n", "proxy": {"host": "p"}, "auth": {"type": "ntlm"}}}
 ]
}"#;

#[test]
fn a_collection_maps_and_hides_every_secret() {
    let bundle = postman::import(COLLECTION.as_bytes(), SEED).expect("imports");
    assert_eq!(bundle.collection.name, "Shop");
    let Auth::Bearer { token } = &bundle.collection.auth else {
        panic!("bearer");
    };
    assert_eq!(stored(&bundle, token), "s3cr3t-marker-collection");
    assert_eq!(bundle.requests().len(), 8);

    let list = request(&bundle, "List");
    assert_eq!(
        list.url,
        "https://{{host}}/books/{{id}}?page=1&api_key={{api_key}}&x=1".replace("&x=1", "")
    );
    assert_eq!(list.params.len(), 1);
    assert!(!list.params[0].enabled);
    assert_eq!(list.headers[1].value, "{{x-api-key}}");
    assert!(!list.headers[2].enabled);
    assert_eq!(list.description, "All books");
    assert_eq!(list.settings.follow_redirects, Some(false));

    let make = request(&bundle, "Make");
    assert!(make.headers.is_empty());
    let Auth::Bearer { token } = &make.auth else {
        panic!("bearer from the header");
    };
    assert_eq!(stored(&bundle, token), "s3cr3t-marker-bearer");
    assert!(matches!(&make.body, Body::Json(b) if b.text.contains("$guid")));

    let form = request(&bundle, "Form");
    let Auth::Basic { password, .. } = &form.auth else {
        panic!("basic");
    };
    assert_eq!(stored(&bundle, password), "s3cr3t-marker-basic");
    assert!(matches!(&form.body, Body::Form(f)
        if f[1].value == FieldValue::Text("{{password}}".to_owned())));

    let upload = request(&bundle, "Upload");
    assert!(matches!(
        &upload.auth,
        Auth::ApiKey {
            placement: ApiKeyPlacement::Query,
            ..
        }
    ));
    assert!(matches!(&upload.body, Body::Multipart(f) if f.len() == 2 && !f[1].enabled));

    let blob = request(&bundle, "Blob");
    assert_eq!(blob.url, "https://example.com/b");
    assert!(matches!(&blob.auth, Auth::Basic { user_name, .. } if user_name == "user"));

    assert!(matches!(
        &request(&bundle, "Graph").body,
        Body::Graphql { .. }
    ));
    assert!(matches!(&request(&bundle, "Graph").auth,
        Auth::Aws { secret_key: SecretValue::Template(t), .. } if t == "{{aws}}"));
    assert!(matches!(&request(&bundle, "Code").auth, Auth::OAuth2(o)
        if o.grant == OAuthGrant::AuthorizationCode && o.redirect_port == Some(5005)));
    assert_eq!(request(&bundle, "Old").auth, Auth::None);

    assert!(
        bundle
            .collection
            .variables
            .iter()
            .any(|v| v.name == "apiToken" && v.value == VariableValue::Secret)
    );
    assert!(
        bundle
            .secrets
            .iter()
            .any(|s| s.value == "s3cr3t-marker-var")
    );

    assert!(bundle.report.scripts);
    for part in [
        "pre-request script",
        "test script",
        "example responses",
        "proxy settings",
        "ntlm authentication",
        "$randomColor",
        "disabled variable",
        "file path is relative",
    ] {
        assert!(reported(&bundle, part), "{part}");
    }
    assert!(bundle.report.title().starts_with("Imported with "));
    assert!(!written(&bundle).contains(MARKER));
    assert!(!format!("{:?}", bundle.auth_secrets).contains(MARKER));
}

#[test]
fn an_environment_keeps_secret_values_apart() {
    let text = r#"{"name": "local", "values": [
        {"key": "host", "value": "example.com", "enabled": true},
        {"key": "pw", "value": "s3cr3t-marker", "type": "secret"},
        {"key": "off", "value": "1", "enabled": false}],
        "_postman_variable_scope": "environment"}"#;
    let bundle = postman::import(text.as_bytes(), SEED).expect("imports");
    let environment = &bundle.environments[0];
    assert_eq!(environment.environment.name, "local");
    assert_eq!(environment.environment.variables.len(), 2);
    assert_eq!(environment.secrets[0].value, "s3cr3t-marker");
    assert!(!written(&bundle).contains(MARKER));
}

#[test]
fn other_versions_and_other_files_are_refused() {
    let v1 = r#"{"info": {"schema": "https://schema.getpostman.com/json/collection/v1.0.0/x"}}"#;
    for text in [v1, "{}", "[]", r#"{"requests": []}"#] {
        assert!(matches!(
            postman::import(text.as_bytes(), SEED),
            Err(ImportError::NotThisFormat(_))
        ));
    }
}
