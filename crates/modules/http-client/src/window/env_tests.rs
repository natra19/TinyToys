//! Environments from the user's side: making one, using a variable, and shared environments
//! beside a collection's own.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};
use tt_http::cookies::JarKey;
use tt_http::store::local::{LocalStore, SecretName};
use tt_http::store::trust::CollectionKey;

use super::desktop::TimerKind;
use super::trust_tests::{ASKS, SECRET, Shop, plain, secret};
use crate::adapters::Dpapi;
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

fn key(setup: &Setup, text: impl Into<SharedString>) {
    let text = text.into();
    let ui = setup.ui();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    setup.settle();
}

fn control(setup: &Setup, with: impl Into<SharedString>) {
    let ui = setup.ui();
    let held = SharedString::from(Key::Control);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
    key(setup, with);
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: held });
    setup.settle();
}

fn type_text(setup: &Setup, text: &str) {
    for c in text.chars() {
        key(setup, c.to_string());
    }
}

/// The dialog's name field filled and confirmed.
fn create(setup: &Setup, name: &str) {
    setup.act("env-new", 0);
    setup.edit("form-name", name);
    setup.act("form-ok", 0);
}

fn shared_ids(setup: &Setup) -> Vec<String> {
    setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        held.secrets
            .shared_environments()
            .iter()
            .map(|e| e.id.clone())
            .collect()
    })
}

fn current(setup: &Setup) -> String {
    setup.data(|d| d.get_env_current()).into()
}

fn url_sent(setup: &Setup, at: usize) -> String {
    setup.desktop.script.asked.lock().expect("asked")[at]
        .url
        .clone()
}

#[test]
fn a_first_environment_from_an_unsaved_request_with_the_keyboard_only() {
    let setup = Setup::opened();
    assert_eq!(current(&setup), "None");
    control(&setup, "e");
    assert!(setup.data(|d| d.get_env_menu_open()));
    let labels: Vec<String> =
        setup.data(|d| d.get_env_options().iter().map(|o| o.label.into()).collect());
    assert_eq!(
        labels,
        [
            "Keep values such as {{base_url}} and switch them at once.",
            "",
            "New environment…",
            "Manage environments…"
        ]
    );
    key(&setup, Key::Return);
    assert_eq!(setup.data(|d| d.get_f_title()), "New environment");
    assert_eq!(setup.data(|d| d.get_f_choices().row_count()), 0);
    type_text(&setup, "local");
    key(&setup, Key::Return);
    assert!(setup.data(|d| d.get_env_view()));
    assert_eq!(setup.data(|d| d.get_env_title()), "local");
    assert!(setup.data(|d| d.get_env_is_active()));
    // the caret is in the empty first row
    type_text(&setup, "base_url");
    // `Secret` comes before the value
    key(&setup, Key::Tab);
    key(&setup, Key::Tab);
    type_text(&setup, "http://127.0.0.1:9");
    assert!(
        setup.desktop.armed(TimerKind::Environment),
        "saves by itself"
    );
    key(&setup, Key::Escape);
    assert!(!setup.data(|d| d.get_env_view()));
    assert_eq!(current(&setup), "local");

    control(&setup, "l");
    type_text(&setup, "{{ba");
    assert_eq!(setup.data(|d| d.get_url()), "{{ba");
    assert_eq!(setup.data(|d| d.get_comp_key()), "url");
    let offered = setup.data(|d| d.get_comp_items().row_data(0)).expect("one");
    assert_eq!(offered.name, "base_url");
    assert_eq!(offered.value, "http://127.0.0.1:9");
    assert_eq!(offered.from, "Environment: local");
    key(&setup, Key::Return);
    assert_eq!(setup.data(|d| d.get_url()), "{{base_url}}");
    assert_eq!(setup.data(|d| d.get_comp_key()), "");
    assert!(
        setup.desktop.requests.borrow().is_empty(),
        "Enter only inserted"
    );
    type_text(&setup, "/users");
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    control(&setup, Key::Return);
    setup.answer();
    assert_eq!(url_sent(&setup, 0), "http://127.0.0.1:9/users");
}

#[test]
fn the_list_moves_closes_and_creates_what_is_missing() {
    let setup = Setup::opened();
    control(&setup, "l");
    type_text(&setup, "{{");
    assert_eq!(setup.data(|d| d.get_comp_items().row_count()), 0);
    type_text(&setup, "to");
    let last = setup.data(|d| d.get_comp_items().row_data(0)).expect("one");
    assert!(last.create);
    key(&setup, Key::Escape);
    assert_eq!(setup.data(|d| d.get_comp_key()), "");
    assert_eq!(setup.data(|d| d.get_url()), "{{to", "Esc only closes");
    type_text(&setup, "k");
    key(&setup, Key::Tab);
    assert_eq!(setup.data(|d| d.get_url()), "{{tok}}");
    assert_eq!(setup.data(|d| d.get_f_title()), "Define a variable");
}

#[test]
fn define_offers_a_new_environment_that_starts_with_the_variable() {
    let setup = Setup::opened();
    setup.edit("url", "http://127.0.0.1:1/{{id}}");
    setup.act("define", 0);
    let choices: Vec<SharedString> = setup.data(|d| d.get_f_choices().iter().collect());
    assert_eq!(choices, ["Globals", "New environment…"]);
    setup.edit("form-name", "42");
    setup.act("form-choose", 1);
    setup.act("form-ok", 0);
    assert_eq!(setup.data(|d| d.get_f_title()), "New environment");
    setup.edit("form-name", "local");
    setup.act("form-ok", 0);
    let row = setup.data(|d| d.get_env_rows().row_data(0)).expect("a row");
    assert_eq!((row.name.as_str(), row.value.as_str()), ("id", "42"));
    setup.act("environments", 0);
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    setup.act("send", 0);
    setup.answer();
    assert_eq!(url_sent(&setup, 0), "http://127.0.0.1:1/42");
}

#[test]
fn shared_and_own_environments_of_one_name_never_mix() {
    let shop = Shop::new();
    shop.environment("local", vec![plain("v", "own")]);
    shop.refocus();
    shop.setup.act("env-new", 0);
    shop.setup.edit("form-name", "local");
    shop.setup.act("form-choose", 1);
    shop.setup.act("form-ok", 0);
    shop.setup.edit("env:0:name", "v");
    shop.setup.edit("env:0:value", "shared");
    shop.setup.act("environments", 0);
    let id = shared_ids(&shop.setup).remove(0);
    shop.setup.edit("url", "http://127.0.0.1:1/{{v}}");
    let script = &shop.setup.desktop.script;
    for at in 0..2 {
        // the collection's own, then the shared one
        shop.setup.act("env-choose", at);
        script.push(Answer::ok(200, &[("Set-Cookie", "sid=1")], "ok"));
        shop.send();
        if !shop.title().is_empty() {
            shop.setup.act("question", 1);
        }
        shop.setup.answer();
    }
    assert!(url_sent(&shop.setup, 0).ends_with("/own"));
    assert!(url_sent(&shop.setup, 1).ends_with("/shared"));
    let cookies = |environment: &str| {
        let key = JarKey::Collection {
            key: shop.key(),
            environment: environment.to_owned(),
        };
        shop.setup.window(|w| {
            let inner = w.inner();
            inner.local.lock().jars.cookies(&key, 0).len()
        })
    };
    assert_eq!((cookies("local"), cookies(&id)), (1, 1));
    let asked = shop.setup.desktop.script.asked.lock().expect("asked");
    assert!(
        !asked[1].headers.iter().any(|(name, _)| name == "Cookie"),
        "the other environment's cookie stays"
    );
}

#[test]
fn a_shared_secret_asks_before_its_first_host_although_it_was_typed_here() {
    let shop = Shop::new();
    create(&shop.setup, "mine");
    // a request of a collection: the choice starts at `This collection`
    let id = shared_ids(&shop.setup);
    assert!(id.is_empty());
    shop.setup.act("environments", 0);
    shop.setup.act("env-new", 0);
    shop.setup.edit("form-name", "mine shared");
    shop.setup.act("form-choose", 1);
    shop.setup.act("form-ok", 0);
    shop.setup.edit("env:0:name", "token");
    shop.setup.act("env-toggle", 0);
    shop.setup.edit("env:0:value", SECRET);
    shop.setup.act("environments", 0);
    shop.setup.edit("url", "http://127.0.0.1:1/{{token}}");
    shop.send();
    assert_eq!(shop.title(), ASKS);
    assert_eq!(shop.waiting(), 0);
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    shop.setup.answer();
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "", "allowed for this host");
}

#[test]
fn a_secret_set_aside_comes_back_when_secret_is_turned_on_again() {
    let shop = Shop::new();
    shop.environment("local", vec![secret("token")]);
    shop.refocus();
    shop.setup.act("environments", 0);
    shop.setup.act("env-show", 0);
    shop.setup.edit("env:0:value", SECRET);
    shop.setup.act("env-toggle", 0);
    let value = || {
        shop.setup
            .data(|d| d.get_env_rows().row_data(0))
            .expect("a row")
            .value
    };
    assert_eq!(value(), "");
    shop.setup.act("env-toggle", 0);
    assert_eq!(value(), SECRET);
    let name = SecretName::EnvironmentVariable {
        environment: "local".to_owned(),
        name: "token".to_owned(),
    };
    let key = shop.key();
    let kept = shop.setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        held.secrets.value(&key, &name).map(str::to_owned)
    });
    assert_eq!(kept.as_deref(), Some(SECRET));
}

#[test]
fn a_shared_environment_is_renamed_duplicated_and_deleted() {
    let setup = Setup::opened();
    create(&setup, "one");
    setup.edit("env:0:name", "v");
    setup.edit("env:0:value", "1");
    create(&setup, "two");
    create(&setup, "ONE");
    assert_eq!(
        setup.data(|d| d.get_f_error()),
        "An environment with this name already exists."
    );
    setup.act("dialog-cancel", 0);
    let ids = shared_ids(&setup);
    setup.act("env-show", 0);
    setup.act("env-use", 0);
    assert_eq!(current(&setup), "one");
    setup.act("env-rename", 0);
    setup.edit("form-name", "first");
    setup.act("form-ok", 0);
    assert_eq!(current(&setup), "first");
    assert_eq!(shared_ids(&setup), ids, "the id stays");

    setup.act("env-duplicate", 0);
    assert_eq!(setup.data(|d| d.get_env_title()), "first copy");
    let row = setup.data(|d| d.get_env_rows().row_data(0)).expect("a row");
    assert_eq!(row.value, "1");

    setup.act("env-show", 0);
    let jar = JarKey::Collection {
        key: CollectionKey::globals(),
        environment: ids[0].clone(),
    };
    // a cookie of this environment, set by a response
    setup.act("environments", 0);
    setup.edit("url", "http://127.0.0.1:1/x");
    let script = &setup.desktop.script;
    script.push(Answer::ok(200, &[("Set-Cookie", "a=1")], "ok"));
    setup.act("send", 0);
    setup.answer();
    let kept = || {
        setup.window(|w| {
            let inner = w.inner();
            inner.local.lock().jars.cookies(&jar, 0).len()
        })
    };
    assert_eq!(kept(), 1);
    setup.act("environments", 0);
    setup.act("env-delete", 0);
    setup.act("question", 0);
    assert_eq!(current(&setup), "None");
    assert_eq!(shared_ids(&setup).len(), 2);
    let (value, cookies) = setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        let value = held.secrets.shared_value(&ids[0], "v").is_some();
        (value, held.jars.cookies(&jar, 0).len())
    });
    assert_eq!((value, cookies), (false, 0));
    setup.settle();
    let stored = LocalStore::new(setup.local(), Dpapi).load_secrets().value;
    let names: Vec<&str> = stored
        .shared_environments()
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names, ["two", "first copy"]);
}

#[test]
fn a_request_saved_into_a_collection_keeps_its_shared_environment() {
    let shop = Shop::new();
    shop.setup.act("new-tab", 0);
    create(&shop.setup, "mine");
    shop.setup.act("environments", 0);
    assert_eq!(current(&shop.setup), "mine");
    shop.setup.edit("url", "http://127.0.0.1:1/x");
    shop.setup.act("save", 0);
    shop.setup.act("form-ok", 0);
    assert_eq!(current(&shop.setup), "mine");
    let id = shared_ids(&shop.setup).remove(0);
    let chosen = shop.setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        held.state.open.first().and_then(|c| c.environment.clone())
    });
    assert_eq!(chosen.as_deref(), Some(id.as_str()));
}

#[test]
fn secret_chosen_on_the_empty_row_masks_the_variable_from_its_first_character() {
    let setup = Setup::opened();
    create(&setup, "local");
    assert!(setup.data(|d| d.get_env_view()));

    setup.act("env-toggle", 0);
    let row = setup.data(|d| d.get_env_rows().row_data(0)).expect("a row");
    assert!(row.blank && row.secret, "only the empty row changes");
    assert_eq!(setup.data(|d| d.get_env_rows().row_count()), 1);
    assert_eq!(setup.data(|d| d.get_env_state()), "Saved");

    setup.edit("env:0:value", "s");
    let row = setup.data(|d| d.get_env_rows().row_data(0)).expect("a row");
    assert!(!row.blank && row.secret && !row.revealed);
    let next = setup.data(|d| d.get_env_rows().row_data(1)).expect("a row");
    assert!(next.blank && !next.secret);
}

#[test]
fn the_example_names_an_ordinary_variable_and_never_a_value() {
    let setup = Setup::opened();
    create(&setup, "local");
    let example = || setup.data(|d| d.get_env_example().to_string());
    assert!(example().starts_with("Type {{base_url}}/v1/books in the URL."));
    setup.act("env-toggle", 0);
    setup.edit("env:0:name", "token");
    assert!(
        example().contains("{{base_url}}"),
        "a secret is not the example"
    );
    setup.edit("env:1:name", "page");
    setup.edit("env:1:value", "314159");
    assert_eq!(
        example(),
        "Type {{page}} in a request. Switch environments to change the value."
    );
}
