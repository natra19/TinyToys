//! One test for each finding of the T7 review.

use std::path::PathBuf;
use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, SharedString};
use tt_core::Module;
use tt_http::model::{Body, Collection, Environment, FORMAT, Request, TextBody, Variable};
use tt_http::store::local::{LocalStore, SecretName, Source};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Expected};

use super::asking::{Ask, host_question, without_default_port};
use super::tree_tests::Made;
use super::trust_tests::{ASKS, EVIL, SECRET, Shop, plain, put, rel, secret};
use crate::adapters::Dpapi;
use crate::jobs::fake::Answer;
use crate::module::OPEN;
use crate::module::tests::Setup;
use crate::trust::SecretRef;

fn environment(dir: &CollectionDir, variables: Vec<Variable>) {
    std::fs::create_dir_all(dir.root().join("environments")).expect("folder");
    let model = Environment {
        format: FORMAT,
        name: "local".to_owned(),
        variables,
    };
    put(dir, &rel("environments/local.toml"), &model);
}

fn read_environment(dir: &CollectionDir, file: &str) -> Environment {
    dir.read::<Environment>(&rel(file)).expect("read").model
}

/// A click where the element is.
fn click(setup: &Setup, id: &str) {
    let element = setup.find(id).expect("an element");
    let (at, size) = (element.absolute_position(), element.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let ui = setup.ui();
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    setup.settle();
}

fn press(setup: &Setup, key: Key) {
    let text = SharedString::from(key);
    let ui = setup.ui();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    setup.settle();
}

/// `Shop` with an environment being edited and not saved.
fn editing() -> Shop {
    let shop = Shop::new();
    environment(&shop.dir, vec![plain("page", "1"), secret("token")]);
    shop.refocus();
    shop.setup.act("environments", 0);
    shop.setup.act("env-show", 0);
    shop.setup.edit("env:0:value", "2");
    shop.setup.edit("env:1:value", SECRET);
    shop
}

#[test]
fn edits_left_behind_are_saved_into_their_own_collection() {
    let shop = editing();
    let folder = tempfile::tempdir().expect("folder");
    let other = CollectionDir::create(
        folder.path(),
        "Other",
        [9; 16],
        tt_win::atomic_file::move_new,
    )
    .expect("a collection");
    environment(&other, vec![plain("page", "1"), secret("token")]);
    put(&other, &rel("get.toml"), &{
        let mut request = crate::request::empty_request();
        request.name = "Elsewhere".to_owned();
        request
    });
    press(&shop.setup, Key::Escape);
    shop.setup.act("open-collection", 0);
    let token = *shop.setup.desktop.picks.borrow().last().expect("a dialog");
    shop.setup.reply(super::desktop::Reply::Picked {
        token,
        path: Some(PathBuf::from(other.root())),
    });
    if shop.row("Elsewhere").is_none() {
        let row = shop.row("Other").expect("the other collection");
        shop.setup
            .act("tree-click", i32::try_from(row).expect("small"));
    }
    shop.click("Elsewhere");

    shop.setup.act("environments", 0);
    assert_eq!(shop.setup.data(|d| d.get_env_title()), "local");

    let file = "environments/local.toml";
    let value = |dir: &CollectionDir| read_environment(dir, file).variables[0].value.clone();
    assert!(value(&shop.dir) == plain("page", "2").value);
    assert!(value(&other) == plain("page", "1").value);
    let id = other
        .read::<Collection>(&rel("collection.toml"))
        .expect("read")
        .model
        .id;
    let key = CollectionKey::new(&id, other.root()).expect("an id");
    let kept = shop
        .setup
        .window(|w| w.inner().local.lock().secrets.names(&key).len());
    assert_eq!(kept, 0);
}

#[test]
fn a_rename_does_not_silence_a_change_made_outside() {
    let made = Made::new();
    made.setup.edit("url", "http://a.test/mine");
    made.change_outside("http://a.test/theirs");
    made.select("One");
    made.setup.act("tree-key", 0);
    made.setup.edit("form-name", "Uno");
    made.setup.act("form-ok", 0);
    made.setup.act("save", 0);
    assert_eq!(made.setup.data(|d| d.get_dialog()), 5);
    assert_eq!(made.read("uno.toml").url, "http://a.test/theirs");
}

#[test]
fn a_tab_without_edits_shows_the_outside_change_after_a_rename() {
    let made = Made::new();
    made.change_outside("http://a.test/theirs");
    made.select("One");
    made.setup.act("tree-key", 0);
    made.setup.edit("form-name", "Uno");
    made.setup.act("form-ok", 0);
    assert_eq!(made.setup.data(|d| d.get_url()), "http://a.test/theirs");
}

#[test]
fn always_allow_on_a_redirect_records_only_what_goes_along() {
    let mut shop = Shop::new();
    shop.collection(|c| c.variables.push(secret("other")));
    // a value of its own, so that the two can be told apart on the wire
    let key = shop.key();
    shop.setup.window(|w| {
        let inner = w.inner();
        let name = SecretName::CollectionVariable("other".to_owned());
        let mut held = inner.local.lock();
        held.secrets
            .set(&key, name, "0ther-value", true, Source::Typed);
    });
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.body = Body::Text(TextBody {
        text: "o={{other}}".to_owned(),
        content_type: None,
    });
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    shop.bind();
    let location = format!("{EVIL}/z");
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(307, &[("Location", location.as_str())], ""));
    script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    let job = shop.setup.desktop.requests.borrow_mut().pop_front();
    let thread = std::thread::spawn(job.expect("a request"));
    for _ in 0..500 {
        shop.setup.settle();
        if shop.title() == ASKS {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let named = shop.setup.data(|d| d.get_q_rows().row_data(0));
    assert_eq!(named.expect("a row").value, "other");
    shop.setup.act("question", 0);
    thread.join().expect("the request ends");
    shop.setup.settle();
    // the header's secret was not part of that answer
    shop.setup.edit("url", &format!("{EVIL}/direct"));
    shop.assert_asks();
}

#[test]
fn a_question_names_every_secret_it_grants() {
    let key = CollectionKey::globals();
    let refs: Vec<SecretRef> = (0..9)
        .map(|n| {
            let name = SecretName::Global(format!("s{n}"));
            SecretRef::new(key.clone(), name, format!("secret-{n}"))
        })
        .collect();
    let question = host_question(Ask::CloseTab { tab: 0 }, &refs, "c", "h".into(), &[], "");
    for n in 0..9 {
        assert!(question.rows[0].1.contains(&format!("secret-{n}")));
    }
}

#[test]
fn a_secret_that_was_never_sent_is_named_too() {
    let mut shop = Shop::new();
    shop.bind();
    shop.collection(|c| c.variables.push(secret("fresh")));
    shop.keep(SecretName::CollectionVariable("fresh".to_owned()));
    shop.refocus();
    shop.setup.edit("url", &format!("{EVIL}/x?f={{{{fresh}}}}"));
    shop.assert_asks();
    let named = shop.setup.data(|d| d.get_q_rows().row_data(0));
    assert_eq!(named.expect("a row").value, "fresh, key");
}

#[test]
fn origins_hide_the_default_port_only() {
    assert_eq!(without_default_port("http://a.test:80"), "http://a.test");
    assert_eq!(without_default_port("https://a.test:443"), "https://a.test");
    assert_eq!(
        without_default_port("https://a.test:80"),
        "https://a.test:80"
    );
    assert_eq!(
        without_default_port("http://a.test:8080"),
        "http://a.test:8080"
    );
}

#[test]
fn a_click_right_after_a_question_appears_does_nothing() {
    let shop = Shop::new();
    shop.bind();
    shop.setup.edit("url", &format!("{EVIL}/x"));
    shop.assert_asks();
    click(&shop.setup, "http-dlg-always");
    assert_eq!(shop.title(), ASKS);
    assert_eq!(shop.waiting(), 0);
    mock_elapsed_time(Duration::from_millis(500));
    shop.setup.turn();
    click(&shop.setup, "http-dlg-always");
    assert_eq!(shop.title(), "");
    assert_eq!(shop.waiting(), 1);
}

#[test]
fn closing_the_collection_saves_the_edits_first() {
    let shop = editing();
    let row = shop.row("Shop").expect("a row");
    shop.setup
        .act("tree-menu", i32::try_from(row).expect("small"));
    shop.setup.act("menu-pick", 4);
    assert_eq!(shop.title(), "");
    assert_eq!(shop.row("Shop"), None, "closed after the save");
    let saved = read_environment(&shop.dir, "environments/local.toml");
    assert!(saved.variables[0].value == plain("page", "2").value);
}

#[test]
fn edits_survive_the_tool_stopping_over_a_changed_file() {
    let mut shop = editing();
    environment(
        &shop.dir,
        vec![plain("page", "from outside"), secret("token")],
    );
    shop.setup.module.stop();
    shop.setup.desktop.run_jobs();
    let outside = read_environment(&shop.dir, "environments/local.toml");
    assert!(outside.variables[0].value == plain("page", "from outside").value);
    let kept = read_environment(&shop.dir, "environments/local-unsaved.toml");
    assert!(kept.variables[0].value == plain("page", "2").value);
}

#[test]
fn a_second_save_during_a_write_is_no_conflict() {
    let made = Made::new();
    made.setup.edit("url", "http://a.test/two");
    made.setup.data(|d| d.invoke_act("save".into(), 0));
    made.setup.data(|d| d.invoke_act("save".into(), 0));
    made.setup.settle();
    assert_eq!(made.setup.data(|d| d.get_dialog()), 0);
    assert_eq!(made.read("one.toml").url, "http://a.test/two");

    let shop = editing();
    shop.setup.data(|d| d.invoke_act("save".into(), 0));
    shop.setup.data(|d| d.invoke_act("save".into(), 0));
    shop.setup.settle();
    assert_eq!(shop.title(), "");
}

#[test]
fn closing_a_tab_with_edits_asks() {
    let made = Made::new();
    let tabs = |made: &Made| made.setup.data(|d| d.get_tabs().row_count());
    made.setup.edit("url", "http://a.test/two");
    made.setup.act("close-tab", -1);
    assert_eq!(made.setup.data(|d| d.get_dialog()), 5);
    made.setup.act("question", -1);
    assert_eq!(made.setup.data(|d| d.get_url()), "http://a.test/two");
    made.setup.act("close-tab", -1);
    made.setup.act("question", 0);
    assert_eq!(made.read("one.toml").url, "http://a.test/two");
    assert_eq!(made.setup.data(|d| d.get_url()), "");

    // an empty tab closes at once, a typed one asks
    made.setup.act("new-tab", 0);
    let before = tabs(&made);
    made.setup.act("close-tab", -1);
    assert_eq!(tabs(&made), before - 1);
    made.setup.edit("url", "http://never.saved/");
    made.setup.act("close-tab", -1);
    assert_eq!(made.setup.data(|d| d.get_dialog()), 5);
    made.setup.act("question", 1);
    assert_eq!(made.setup.data(|d| d.get_url()), "");
}

#[test]
fn a_file_does_not_follow_a_redirect_without_an_answer() {
    let shop = Shop::new();
    std::fs::write(shop.dir.root().join("data.bin"), "payload").expect("file");
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.headers.clear();
    request.body = Body::File {
        file: "data.bin".to_owned(),
        content_type: None,
    };
    shop.dir
        .save(&rel("get.toml"), &request, Expected::Overwrite)
        .expect("saved");
    shop.refocus();
    let script = &shop.setup.desktop.script;
    let location = format!("{EVIL}/z");
    script.push(Answer::ok(307, &[("Location", location.as_str())], ""));
    script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "Let this collection read a file?");
    shop.setup.act("question", 0);
    let job = shop.setup.desktop.requests.borrow_mut().pop_front();
    let thread = std::thread::spawn(job.expect("a request"));
    for _ in 0..500 {
        shop.setup.settle();
        if !shop.title().is_empty() || thread.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(shop.title(), "Send a file to a new host?");
    shop.setup.act("question", -1);
    thread.join().expect("the request ends");
    shop.setup.settle();
    assert_eq!(
        shop.setup.desktop.script.asked.lock().expect("asked").len(),
        1
    );
}

#[test]
fn nothing_is_written_over_the_local_files_before_they_were_read() {
    // the testing backend, then a tool whose window has not read anything yet
    drop(Setup::opened());
    let mut setup = Setup::started();
    let store = LocalStore::new(setup.local(), Dpapi);
    let globals = CollectionKey::globals();
    let old = SecretName::Global("old".to_owned());
    let mut secrets = store.load_secrets().value;
    secrets.set(&globals, old.clone(), SECRET, true, Source::Typed);
    store.save_secrets(&secrets).expect("written");

    setup.module.on_action(OPEN);
    setup.data(|d| {
        d.invoke_act("environments".into(), 0);
        d.invoke_edited("env:0:name".into(), "new".into());
        d.invoke_edited("env:0:value".into(), "1".into());
        d.invoke_act("env-save".into(), 0);
    });
    setup.settle();
    let kept = store.load_secrets().value;
    assert_eq!(kept.value(&globals, &old), Some(SECRET));
}

#[test]
fn the_keyboard_menu_opens_at_the_selected_row() {
    let made = Made::new();
    made.setup.turn();
    let y = |made: &Made| made.setup.data(|d| d.get_menu_y());
    // the second row, clicked with the pointer, which also gives the tree the keyboard
    let rows = i_slint_backend_testing::ElementQuery::from_root(&made.setup.ui())
        .match_descendants()
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|l| l.starts_with("GET One"))
        })
        .find_all();
    let row = rows.first().expect("the row");
    let at = row.absolute_position();
    let size = row.size();
    let position = LogicalPosition::new(at.x + 60.0, at.y + size.height / 2.0);
    let ui = made.setup.ui();
    let button = PointerEventButton::Left;
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    made.setup.settle();
    press(&made.setup, Key::Menu);
    assert!(made.setup.data(|d| d.get_menu_open()));
    assert!(
        (y(&made) - (at.y + size.height)).abs() < 1.0,
        "{}",
        y(&made)
    );
}

#[test]
fn reserved_names_and_a_change_of_case_rename_safely() {
    let made = Made::new();
    made.select("One");
    made.setup.act("tree-key", 0);
    made.setup.edit("form-name", "CON");
    made.setup.act("form-ok", 0);
    assert_eq!(made.files(), ["con-1.toml"]);
    std::fs::rename(made.root().join("con-1.toml"), made.root().join("Two.toml")).expect("renamed");
    made.setup.act("focused", 0);
    made.select("CON");
    made.setup.act("tree-key", 0);
    made.setup.edit("form-name", "Two");
    made.setup.act("form-ok", 0);
    assert_eq!(made.files(), ["two.toml"]);
}
