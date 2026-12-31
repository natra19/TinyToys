//! The settings of a collection and a folder, and what trust holds for what is typed there.

use slint::platform::WindowEvent;
use slint::{ComponentHandle, Model};
use tt_http::assemble;
use tt_http::model::{Auth, Body, Collection, Folder, SecretValue, VariableValue};
use tt_http::store::Expected;
use tt_http::store::local::{OriginDecision, SecretName, Secrets, Source};
use tt_http::store::trust::CollectionKey;

use super::trust_tests::{ASKS, EVIL, GOOD, Shop, rel};
use crate::jobs::fake::Answer;

const TYPED: &str = "s3cret-typed";

/// The row menu's settings: the sixth of a collection, the first of a folder.
fn open_settings(shop: &Shop, row: &str, item: i32) {
    let at = shop.row(row).expect("a row");
    shop.setup
        .act("tree-menu", i32::try_from(at).expect("small"));
    shop.setup.act("menu-pick", item);
}

fn collection_settings(shop: &Shop) {
    open_settings(shop, "Shop", 5);
    assert!(shop.setup.data(|d| d.get_set_open()));
}

fn collection(shop: &Shop) -> Collection {
    let file = shop.dir.read::<Collection>(&rel("collection.toml"));
    file.expect("collection").model
}

fn folder(shop: &Shop, path: &str) -> Folder {
    let file = shop.dir.read::<Folder>(&rel(path));
    file.expect("folder").model
}

/// A request that only inherits, so that the collection's secrets are all it sends.
fn plain_request(shop: &Shop) {
    let mut request = shop
        .dir
        .read::<tt_http::model::Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.headers.clear();
    shop.dir
        .save(&rel("get.toml"), &request, Expected::Overwrite)
        .expect("saved");
    shop.refocus();
}

fn sent(shop: &Shop, at: usize) -> String {
    let asked = shop.setup.desktop.script.asked.lock().expect("asked");
    format!("{} {:?}", asked[at].url, asked[at].headers)
}

/// Sends to the good host without a question, then asks about another one.
fn goes_to_good_and_asks_for_evil(shop: &Shop, carried: &str) {
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "");
    shop.setup.answer();
    assert!(sent(shop, 0).contains(carried), "{}", sent(shop, 0));
    shop.setup.edit("url", &format!("{EVIL}/x"));
    shop.assert_asks();
}

#[test]
fn an_auth_secret_typed_in_the_settings_is_stored_and_asks_about_another_host() {
    let shop = Shop::new();
    plain_request(&shop);
    collection_settings(&shop);
    shop.setup.act("auth-kind", 3);
    shop.setup.edit("auth-secret", TYPED);
    assert!(shop.setup.data(|d| d.get_set_unsaved()));
    shop.setup.act("save", 0);
    assert!(!shop.setup.data(|d| d.get_set_unsaved()));
    let text = std::fs::read_to_string(shop.dir.root().join("collection.toml")).expect("file");
    assert!(!text.contains(TYPED), "{text}");
    assert!(matches!(
        collection(&shop).auth,
        Auth::Bearer {
            token: SecretValue::Stored(_)
        }
    ));
    assert_eq!(shop.setup.data(|d| d.get_auth_secret()), TYPED);
    shop.setup.act("set-close", 0);
    goes_to_good_and_asks_for_evil(&shop, TYPED);
}

#[test]
fn a_secret_variable_typed_in_the_settings_is_stored_and_asks_about_another_host() {
    let shop = Shop::new();
    collection_settings(&shop);
    // `base`, `key`, then the new row
    shop.setup.edit("set:2:name", "token");
    shop.setup.act("set-toggle", 2);
    shop.setup.edit("set:2:value", TYPED);
    shop.setup.edit("set-headers:0:name", "X-Token");
    shop.setup.edit("set-headers:0:value", "{{token}}");
    shop.setup.act("set-save", 0);
    let text = std::fs::read_to_string(shop.dir.root().join("collection.toml")).expect("file");
    assert!(!text.contains(TYPED), "{text}");
    let saved = collection(&shop);
    assert!(saved.variables[2].value == VariableValue::Secret);
    assert_eq!(saved.headers[0].name, "X-Token");
    shop.setup.act("set-close", 0);
    goes_to_good_and_asks_for_evil(&shop, TYPED);
}

#[test]
fn a_folder_has_its_own_settings_and_its_name_is_its_directory() {
    let shop = Shop::new();
    open_settings(&shop, "Shop", 1);
    shop.setup.edit("form-name", "Books");
    shop.setup.act("form-ok", 0);
    open_settings(&shop, "Books", 0);
    assert!(shop.setup.data(|d| d.get_set_folder()));
    assert_eq!(shop.setup.data(|d| d.get_auth_kind()), 0, "inherits");
    shop.setup.edit("set:0:name", "page");
    shop.setup.edit("set:0:value", "7");
    shop.setup.edit("set-name", "Old books");
    shop.setup.act("save", 0);
    let saved = folder(&shop, "old-books/folder.toml");
    assert_eq!(saved.name, "Old books");
    assert_eq!(saved.variables[0].name, "page");
    assert!(!shop.dir.root().join("books").exists());
    assert!(!shop.setup.data(|d| d.get_set_unsaved()));
    // still the same folder's: another edit saves into it
    shop.setup.edit("set:0:value", "8");
    shop.setup.act("save", 0);
    let saved = folder(&shop, "old-books/folder.toml");
    assert!(saved.variables[0].value == VariableValue::Plain("8".to_owned()));
}

#[test]
fn settings_changed_outside_ask_before_anything_is_written() {
    let mut shop = Shop::new();
    collection_settings(&shop);
    shop.setup.edit("set:0:value", "http://mine.test");
    shop.collection(|c| {
        c.variables[0].value = VariableValue::Plain("http://theirs.test".to_owned());
    });
    shop.refocus();
    shop.setup.act("save", 0);
    assert_eq!(shop.title(), "This file changed on disk");
    let now = |shop: &Shop| collection(shop).variables[0].value.clone();
    assert!(now(&shop) == VariableValue::Plain("http://theirs.test".to_owned()));
    shop.setup.act("question", 0);
    assert!(now(&shop) == VariableValue::Plain("http://mine.test".to_owned()));

    // a reorder writes the same file and is no conflict
    shop.setup.edit("set:0:value", "http://third.test");
    shop.collection(|c| c.order = vec!["get.toml".to_owned()]);
    shop.refocus();
    shop.setup.act("save", 0);
    assert_eq!(shop.title(), "");
    assert_eq!(collection(&shop).order, ["get.toml"]);
}

#[test]
fn closing_asks_about_unsaved_settings_and_a_second_save_is_no_conflict() {
    let shop = Shop::new();
    collection_settings(&shop);
    shop.setup.edit("set:0:value", "http://new.test");
    shop.setup
        .ui()
        .window()
        .dispatch_event(WindowEvent::CloseRequested);
    shop.setup.settle();
    assert_eq!(shop.title(), "Save the settings' changes?");
    shop.setup.act("question", -1);
    assert!(shop.setup.is_open());
    shop.setup.data(|d| d.invoke_act("save".into(), 0));
    shop.setup.data(|d| d.invoke_act("save".into(), 0));
    shop.setup.settle();
    assert_eq!(shop.title(), "");
    let value = collection(&shop).variables[0].value.clone();
    assert!(value == VariableValue::Plain("http://new.test".to_owned()));
}

#[test]
fn open_and_edit_lead_to_the_place_that_sets_it() {
    let mut shop = Shop::new();
    shop.collection(|c| {
        c.auth = Auth::Bearer {
            token: SecretValue::Template("{{key}}".to_owned()),
        };
    });
    shop.refocus();
    assert!(shop.setup.data(|d| d.get_inherit_open()));
    shop.setup.act("inherit-open", 0);
    assert!(shop.setup.data(|d| d.get_set_open()));
    assert_eq!(shop.setup.data(|d| d.get_auth_kind()), 3);

    shop.setup.act("set-close", 0);
    shop.setup.edit("url", "{{base}}/x");
    shop.setup.act("caret", 3);
    shop.setup.act("variable-card", 0);
    assert!(shop.setup.data(|d| d.get_var_can_edit()));
    shop.setup.act("card-edit", 0);
    assert!(shop.setup.data(|d| d.get_set_open()));
    assert_eq!(shop.setup.data(|d| d.get_set_vars().row_count()), 3);
}

#[test]
fn a_request_moved_into_a_folder_still_asks_about_another_host() {
    let shop = Shop::new();
    shop.bind();
    open_settings(&shop, "Shop", 1);
    shop.setup.edit("form-name", "Books");
    shop.setup.act("form-ok", 0);
    let at = shop.row("Get").expect("the request");
    shop.setup
        .act("tree-menu", i32::try_from(at).expect("small"));
    // `Move to…`, to the one folder offered
    shop.setup.act("menu-pick", 3);
    shop.setup.act("form-ok", 0);
    assert!(shop.dir.root().join("books/get.toml").is_file());
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "");
    shop.setup.answer();
    shop.setup.edit("url", &format!("{EVIL}/x"));
    shop.send();
    assert_eq!(shop.title(), ASKS);
    assert_eq!(shop.waiting(), 0);
}

#[test]
fn a_secret_copied_into_another_collection_takes_no_host_along() {
    let from = CollectionKey::new(
        "07070707-0707-4707-8707-070707070707",
        std::path::Path::new("C:/a"),
    )
    .expect("key");
    let to = CollectionKey::new(
        "09090909-0909-4909-8909-090909090909",
        std::path::Path::new("C:/b"),
    )
    .expect("key");
    let name = SecretName::Auth("00ff".to_owned());
    let good = assemble::Origin {
        https: false,
        host: GOOD.trim_start_matches("http://").to_owned(),
        port: 80,
    };
    let mut secrets = Secrets::default();
    secrets.set(&from, name.clone(), TYPED, true, Source::Typed);
    secrets.allow(&from, &name, &good);
    let mut request = crate::request::empty_request();
    request.auth = Auth::Bearer {
        token: SecretValue::Stored("00ff".to_owned()),
    };
    request.body = Body::None;
    let at = crate::collections::save::Move {
        from: Some(&from),
        to: Some(&to),
        typed: false,
    };
    assert!(crate::collections::save::keep_secrets(
        &mut request,
        None,
        &mut secrets,
        &at
    ));
    assert_eq!(secrets.value(&to, &name), Some(TYPED));
    assert!(matches!(
        secrets.decide(&to, &name, &good),
        OriginDecision::Ask { .. }
    ));
}

/// Each of the newer sign-ins typed into the open settings and saved; the file holds no secret.
fn newer_sign_ins(shop: &Shop, file: &str, saved: impl Fn() -> Auth) {
    let setup = &shop.setup;
    let write = || {
        setup.act("save", 0);
        assert!(!setup.data(|d| d.get_set_unsaved()));
        let text = std::fs::read_to_string(shop.dir.root().join(file)).expect("file");
        assert!(!text.contains(TYPED), "{text}");
    };
    setup.act("auth-kind", 5);
    setup.act("auth-choice:grant", 1);
    setup.edit("auth-x:token-url", "https://id.test/token");
    setup.edit("auth-x:client-id", "app");
    setup.edit("auth-x:client-secret", TYPED);
    assert!(setup.data(|d| d.get_auth_hint()).contains("from a request"));
    write();
    assert!(matches!(
        saved(),
        Auth::OAuth2(o) if o.client_id == "app" && matches!(o.client_secret, SecretValue::Stored(_))
    ));
    setup.act("auth-kind", 6);
    setup.edit("auth-x:user-name", "ada");
    setup.edit("auth-x:password", TYPED);
    write();
    assert!(matches!(
        saved(),
        Auth::Digest { user_name, password: SecretValue::Stored(_) } if user_name == "ada"
    ));
    setup.act("auth-kind", 7);
    setup.edit("auth-x:access-key", "AKID");
    setup.edit("auth-x:secret-key", TYPED);
    setup.edit("auth-x:region", "eu-west-1");
    setup.edit("auth-x:service", "s3");
    write();
    assert!(matches!(
        saved(),
        Auth::Aws { region, secret_key: SecretValue::Stored(_), .. } if region == "eu-west-1"
    ));
    setup.act("auth-kind", 8);
    assert!(
        setup
            .data(|d| d.get_auth_hint())
            .contains("Each request chooses")
    );
    write();
    assert!(matches!(saved(), Auth::ClientCert));
}

#[test]
fn the_newer_sign_ins_are_set_up_in_collection_and_folder_settings() {
    let shop = Shop::new();
    collection_settings(&shop);
    newer_sign_ins(&shop, "collection.toml", || collection(&shop).auth);
    shop.setup.act("set-close", 0);
    open_settings(&shop, "Shop", 1);
    shop.setup.edit("form-name", "Books");
    shop.setup.act("form-ok", 0);
    open_settings(&shop, "Books", 0);
    let file = "books/folder.toml";
    newer_sign_ins(&shop, file, || folder(&shop, file).auth);
}
