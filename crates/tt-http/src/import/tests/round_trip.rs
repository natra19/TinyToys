use super::*;
use crate::export::{self, Export, Options};

const WITH: Options<'static> = Options {
    include_secrets: true,
    local_settings: &[],
};

fn text(export: &Export) -> String {
    export
        .files
        .iter()
        .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
        .collect()
}

/// The values behind the keys, so that two imports with other keys compare.
fn resolved(bundle: &Bundle) -> Vec<Request> {
    bundle
        .requests()
        .into_iter()
        .map(|(_, request)| {
            let mut request = request.clone();
            let value = |field: &mut SecretValue| {
                if matches!(field, SecretValue::Stored(_)) {
                    *field = SecretValue::Template(stored(bundle, field).to_owned());
                }
            };
            match &mut request.auth {
                Auth::Basic { password, .. } | Auth::Digest { password, .. } => value(password),
                Auth::Bearer { token } => value(token),
                Auth::ApiKey { value: v, .. } => value(v),
                Auth::OAuth2(oauth) => value(&mut oauth.client_secret),
                Auth::Aws {
                    access_key,
                    secret_key,
                    session_token,
                    ..
                } => {
                    value(access_key);
                    value(secret_key);
                    value(session_token);
                }
                Auth::Inherit | Auth::None | Auth::ClientCert => {}
            }
            request
        })
        .collect()
}

fn source() -> Bundle {
    postman::import(super::postman_files::COLLECTION.as_bytes(), SEED).expect("imports")
}

#[test]
fn postman_keeps_everything_over_a_round_trip() {
    let mut first = source();
    let environment = r#"{"name": "local", "values": [
        {"key": "host", "value": "example.com"},
        {"key": "pw", "value": "s3cr3t-marker-env", "type": "secret"}]}"#;
    first.environments = postman::import(environment.as_bytes(), SEED)
        .expect("imports")
        .environments;
    let export = export::postman::export(&first, WITH);
    assert!(export.has_secret);
    assert_eq!(export.files.len(), 2);
    let second = postman::import(&export.files[0].bytes, [9; 16]).expect("imports");
    assert_eq!(resolved(&first), resolved(&second));
    // Variables made from literals come back under the same names.
    assert!(first.collection.variables == second.collection.variables);
    let values = |b: &Bundle| {
        let mut list: Vec<(String, String)> = b
            .secrets
            .iter()
            .map(|s| (s.name.clone(), s.value.clone()))
            .collect();
        list.sort();
        list
    };
    assert_eq!(values(&first), values(&second));
    let environment = postman::import(&export.files[1].bytes, [9; 16]).expect("imports");
    assert!(environment.environments == first.environments);
}

#[test]
fn an_export_without_secrets_holds_none() {
    let bundle = source();
    let options = Options::default();
    for export in [
        export::postman::export(&bundle, options),
        export::http_file::export(&bundle, options),
    ] {
        let text = text(&export);
        assert!(!export.has_secret);
        assert!(!text.contains("s3cr3t-marker-c"), "{text}");
        assert!(!text.contains("s3cr3t-marker-b"), "{text}");
        assert!(!text.contains("s3cr3t-marker-q"), "{text}");
        assert!(!text.contains("s3cr3t-marker-v"), "{text}");
        assert!(!text.contains("s3cr3t-marker-h"), "{text}");
        assert!(!text.contains("s3cr3t-marker-f"), "{text}");
        assert!(text.contains("{{token}}"));
        assert!(export.left_out.iter().any(|l| l.what == "secret values"));
        assert!(!format!("{export:?}").contains(MARKER));
    }
}

#[test]
fn literals_of_hand_written_files_are_hidden_too() {
    let mut bundle = Bundle::new("hand");
    let mut request = empty_request("r");
    request.url = "https://u:s3cr3t-marker@example.com/?password=s3cr3t-marker".to_owned();
    request.auth = Auth::Bearer {
        token: SecretValue::Template("s3cr3t-marker".to_owned()),
    };
    bundle.items.push(Item::Request(Box::new(request)));
    let export = export::postman::export(&bundle, Options::default());
    assert!(!text(&export).contains(MARKER), "{}", text(&export));
}

#[test]
fn http_keeps_what_the_format_can_say_over_a_round_trip() {
    let first =
        http_file::import(super::http_file_files::FILE.as_bytes(), "shop", SEED).expect("imports");
    let export = export::http_file::export(&first, WITH);
    let second = http_file::import(&export.files[0].bytes, "shop", [9; 16]).expect("imports again");
    let (before, after) = (resolved(&first), resolved(&second));
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((&a.name, &a.method, &a.url), (&b.name, &b.method, &b.url));
        assert!(a.headers == b.headers, "headers of {}", a.name);
        assert!(a.auth == b.auth, "auth of {}", a.name);
        assert!(a.body == b.body, "body of {}: {}", a.name, text(&export));
        assert!(a == b, "{}", a.name);
    }
    assert!(first.collection.variables == second.collection.variables);
}

#[test]
fn http_export_lists_what_it_leaves_out() {
    let mut bundle = source();
    let settings = ["List".to_owned()];
    let options = Options {
        include_secrets: false,
        local_settings: &settings,
    };
    bundle.environments = http_file::environments(
        br#"{"dev": {"host": "example.com", "token": "s3cr3t-marker"}}"#,
        false,
        SEED,
    )
    .expect("imports")
    .environments;
    let export = export::http_file::export(&bundle, options);
    let what: Vec<&str> = export.left_out.iter().map(|l| l.what.as_str()).collect();
    for part in [
        "other than Basic and Bearer",
        "kept on this PC",
        "unchecked",
        "folder",
    ] {
        assert!(what.iter().any(|w| w.contains(part)), "{part}: {what:?}");
    }
    assert_eq!(export.files[1].name, "http-client.env.json");
    assert_eq!(export.files.len(), 2);
    assert!(!text(&export).contains("s3cr3t-marker-env"));
    let with = export::http_file::export(&bundle, WITH);
    assert!(
        with.files
            .iter()
            .any(|f| f.name == "http-client.private.env.json")
    );
}

#[test]
fn an_open_collection_exports_with_the_secrets_of_this_pc() {
    use crate::store::CollectionDir;
    use crate::store::local::{SecretName, Secrets, Source};
    use crate::store::trust::CollectionKey;

    let folder = tempfile::tempdir().expect("temp folder");
    std::fs::write(
        folder.path().join("collection.toml"),
        "format = 1\nid = \"a\"\nname = \"Disk\"\n[auth]\ntype = \"bearer\"\n\
         token = { secret = \"00112233445566aa\" }\n\
         [[variables]]\nname = \"pw\"\nsecret = true\n",
    )
    .expect("writes");
    std::fs::write(
        folder.path().join("one.toml"),
        "format = 1\nurl = \"https://example.com\"\n",
    )
    .expect("writes");
    let dir =
        CollectionDir::open(folder.path(), |from, to| std::fs::rename(from, to)).expect("opens");
    let tree = dir.load();
    let key = CollectionKey::new("a", dir.root()).expect("key");
    let mut secrets = Secrets::default();
    let auth = SecretName::Auth("00112233445566aa".to_owned());
    secrets.set(&key, auth, "s3cr3t-marker-auth", true, Source::Typed);
    let variable = SecretName::CollectionVariable("pw".to_owned());
    secrets.set(&key, variable, "s3cr3t-marker-pw", true, Source::Typed);

    let bundle = export::from_tree(&tree, &secrets, &key).expect("a bundle");
    let with = export::postman::export(&bundle, WITH);
    assert!(text(&with).contains("s3cr3t-marker-auth"));
    assert!(text(&with).contains("s3cr3t-marker-pw"));
    let without = export::postman::export(&bundle, Options::default());
    assert!(!text(&without).contains(MARKER));
}

#[test]
fn environments_stop_at_two_hundred() {
    let environments: Vec<String> = (0..201)
        .map(|n| format!(r#""e{n}": {{"a": "1"}}"#))
        .collect();
    let text = format!("{{{}}}", environments.join(","));
    let bundle = http_file::environments(text.as_bytes(), false, SEED).expect("imports");
    assert_eq!(bundle.environments.len(), 200);
    assert!(reported(&bundle, "200 environments"));
}
