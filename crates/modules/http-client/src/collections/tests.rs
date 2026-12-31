use tt_http::model::{Auth, SecretValue};
use tt_http::store::local::{SecretName, Secrets};
use tt_http::store::trust::CollectionKey;

use super::save::{Move, keep_secrets};
use crate::request::empty_request;

fn bearer(token: SecretValue) -> Auth {
    Auth::Bearer { token }
}

#[test]
fn a_literal_secret_is_kept_here_and_the_file_gets_a_reference() {
    let folder = tempfile::tempdir().expect("folder");
    let key =
        CollectionKey::new("0b7e6a4e-1111-4222-8333-444455556666", folder.path()).expect("a key");
    let mut secrets = Secrets::default();
    let mut request = empty_request();
    request.auth = bearer(SecretValue::Template("hunter2".to_owned()));
    let at = Move {
        from: None,
        to: Some(&key),
        typed: true,
    };
    assert!(keep_secrets(&mut request, None, &mut secrets, &at));
    let Auth::Bearer {
        token: SecretValue::Stored(first),
    } = request.auth.clone()
    else {
        panic!("a reference");
    };
    let name = SecretName::Auth(first.clone());
    assert_eq!(secrets.value(&key, &name), Some("hunter2"));

    // typed over it, it stays the same secret
    let before = request.auth.clone();
    request.auth = bearer(SecretValue::Template("hunter3".to_owned()));
    assert!(keep_secrets(&mut request, Some(&before), &mut secrets, &at));
    assert!(request.auth == before);
    assert_eq!(secrets.value(&key, &name), Some("hunter3"));
}

#[test]
fn a_variable_stays_text_and_a_collection_without_an_id_keeps_no_secret() {
    let mut secrets = Secrets::default();
    let at = Move {
        from: None,
        to: None,
        typed: true,
    };
    let mut request = empty_request();
    request.auth = bearer(SecretValue::Template("{{token}}".to_owned()));
    assert!(keep_secrets(&mut request, None, &mut secrets, &at));
    request.auth = bearer(SecretValue::Template("hunter2".to_owned()));
    assert!(!keep_secrets(&mut request, None, &mut secrets, &at));
}
