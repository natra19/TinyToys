//! The second review of 2026-12-29: files, tabs, the command and the export.

use slint::ComponentHandle;
use tt_http::model::{Body, BodyField, CaptureKeep, FieldValue};
use tt_http::store::local::LocalStore;
use tt_http::store::trust::CollectionKey;

use super::asking::{Ask, Question};
use super::audit_file_tests::{files_named, outside_file, pick, with_files};
use super::audit_tests::{logged_in, row, shown};
use super::desktop::Reply;
use super::trust_tests::{EVIL, GOOD, Shop};
use crate::adapters::Dpapi;
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

const TOKEN: &str = "tok-3f9a2c71";
const READ: &str = "Let this collection read a file?";

fn answered(shop: &Shop, answer: Answer) {
    shop.setup.desktop.script.push(answer);
    shop.send();
    assert_eq!(shop.title(), "");
    shop.setup.answer();
}

#[test]
fn a_picked_file_counts_for_the_first_host_it_was_sent_to_and_goes_with_its_request() {
    let shop = Shop::new();
    let (file, path) = outside_file(&shop);
    shop.setup.act("file-choose", 0);
    pick(&shop, file.path().to_path_buf());
    answered(&shop, Answer::ok(200, &[], "ok"));
    let elsewhere = |url: &str| {
        shop.setup.edit("url", url);
        shop.send();
    };
    shop.setup.act("save", 0);
    elsewhere("{{base}}/x");
    assert_eq!(shop.title(), "", "the same host");
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.answer();
    elsewhere(&format!("{EVIL}/x"));
    assert_eq!(shop.title(), READ, "another host");
    shop.setup.act("question", -1);
    shop.setup.edit("url", "{{base}}/x");
    shop.setup.act("save", 0);
    shop.setup.window(|w| {
        let inner = w.inner();
        let root = inner.state.borrow().current().draft.collection.clone();
        let target = crate::collections::Target::Request(
            root.expect("a collection"),
            super::trust_tests::rel("get.toml"),
        );
        inner.delete(target, true);
    });
    shop.setup.settle();
    // another request at the same path, with the same body
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::File {
            file: path.clone(),
            content_type: None,
        };
    });
    shop.click("Get");
    shop.send();
    assert_eq!(shop.title(), READ, "the pick went with the request");
}

#[test]
fn an_answer_given_in_an_unsaved_tab_is_no_answer_for_a_collection() {
    let shop = Shop::new();
    let (_file, path) = outside_file(&shop);
    shop.setup.act("new-tab", 0);
    shop.setup.window(|w| {
        let inner = w.inner();
        inner.change(|draft| {
            draft.request.url = format!("{GOOD}/x");
            draft.request.method = "POST".to_owned();
            draft.request.body = Body::File {
                file: path.clone(),
                content_type: None,
            };
        });
    });
    shop.send();
    assert_eq!(shop.title(), "Let this request read a file?");
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    shop.setup.answer();
    answered(&shop, Answer::ok(200, &[], "ok"));
    shop.click("Get");
    shop.send();
    assert_eq!(shop.title(), READ);
}

#[test]
fn a_redirect_that_would_take_more_than_fifty_files_is_refused() {
    let names: Vec<String> = (0..50).map(|n| format!("f{n:02}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shop = with_files(&names);
    shop.send();
    assert_eq!(files_named(&shop).len(), 50);
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    shop.setup.answer();
    let fifty_first = "g.txt";
    std::fs::write(shop.dir.root().join(fifty_first), "x").expect("a file");
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Multipart(
            names
                .iter()
                .chain([&fifty_first])
                .map(|name| BodyField {
                    name: (*name).to_owned(),
                    value: FieldValue::File((*name).to_owned()),
                    enabled: true,
                    content_type: None,
                })
                .collect(),
        );
    });
    shop.send();
    assert_eq!(shop.title(), "Let this collection read a file?");
    shop.setup.act("question", -1);
}

#[test]
fn large_graphql_variables_are_not_put_into_an_editor() {
    let shop = Shop::new();
    let large = format!("{{\"a\":\"{}\"}}", "v".repeat(300 * 1024));
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Graphql {
            query: "{ a }".to_owned(),
            variables: large.clone(),
        };
    });
    assert!(shop.setup.data(|d| d.get_gql_too_large()));
    assert_eq!(shop.setup.data(|d| d.get_gql_variables()), "");
    assert_eq!(shop.setup.data(|d| d.get_gql_lines()), "");
    assert_eq!(
        shop.setup.data(|d| d.get_body_status()),
        "Too large to edit here."
    );
    let glanced = shop.setup.window(|w| {
        let inner = w.inner();
        let request = inner.state.borrow().current().draft.request.clone();
        let wire = crate::request::prepare::glanced(&request, &inner.scope()).expect("a wire");
        match wire.body {
            tt_http::assemble::WireBody::Text(text) => text.len(),
            _ => panic!("text"),
        }
    });
    assert!(glanced < 1024, "{glanced}");
}

#[test]
fn use_this_value_does_not_replace_a_question_that_came_meanwhile() {
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/list");
    let json = [("Content-Type", "application/json")];
    setup
        .desktop
        .script
        .push(Answer::ok(200, &json, r#"{"id":"b-204"}"#));
    setup.act("send", 0);
    setup.answer();
    setup.window(|w| w.inner().viewer.reveal(crate::viewer::Side::Left, 1, 0));
    setup.data(|d| d.invoke_act("use-value".into(), 0));
    setup.window(|w| {
        w.inner().put_question(Question {
            title: "Waiting?".to_owned(),
            rows: Vec::new(),
            text: String::new(),
            buttons: vec![("no", "No")],
            ask: Ask::CloseTab { tab: 0 },
        });
        w.inner().sync();
    });
    setup.settle();
    assert_eq!(setup.data(|d| d.get_dialog()), 5);
    assert_eq!(setup.data(|d| d.get_q_title()), "Waiting?");
}

#[test]
fn keeping_the_secrets_of_a_moved_collection_says_when_it_is_refused() {
    for back in [true, false] {
        let shop = Shop::new();
        let old = shop.dir.root().to_owned();
        let elsewhere = tempfile::tempdir().expect("folder");
        let copy = elsewhere.path().join("Shop");
        std::fs::create_dir(&copy).expect("folder");
        for file in ["collection.toml", "get.toml"] {
            std::fs::copy(old.join(file), copy.join(file)).expect("copied");
        }
        std::fs::remove_dir_all(&old).expect("moved away");
        shop.setup.act("open-collection", 0);
        let token = *shop.setup.desktop.picks.borrow().last().expect("a dialog");
        shop.setup.reply(Reply::Picked {
            token,
            path: Some(copy.clone()),
        });
        assert_eq!(shop.title(), "Is this the collection that was moved?");
        if back {
            std::fs::create_dir(&old).expect("back again");
        } else {
            let file = std::fs::canonicalize(&copy).expect("canonical");
            let id = shop.setup.window(|w| {
                let inner = w.inner();
                let state = inner.state.borrow();
                state.books.get(&file).and_then(|book| book.key())
            });
            let key: CollectionKey = id.expect("a key");
            shop.setup.window(|w| {
                let name = tt_http::store::local::SecretName::CollectionVariable("key".into());
                w.inner().local.lock().secrets.set(
                    &key,
                    name,
                    "another",
                    true,
                    tt_http::store::local::Source::Typed,
                );
            });
        }
        shop.setup.act("question", 0);
        let said = shop.setup.data(|d| d.get_message()).to_string();
        let why = if back {
            "Secrets not taken over: the old folder is still there."
        } else {
            "Secrets not taken over: this folder already has its own."
        };
        assert_eq!(said, why);
    }
}

#[test]
fn a_missing_path_is_compared_off_the_ui_thread() {
    let shop = Shop::new();
    let root = std::fs::canonicalize(shop.dir.root()).expect("canonical");
    let written = shop.dir.root().to_string_lossy().into_owned();
    let listed = |shop: &Shop| {
        shop.setup
            .window(|w| w.inner().state.borrow().books.missing.len())
    };
    shop.setup.window(|w| {
        let inner = w.inner();
        inner.state.borrow_mut().books.missing.push(written.clone());
        inner.drop_missing(root.clone());
    });
    assert_eq!(listed(&shop), 1, "not yet asked");
    shop.setup.settle();
    assert_eq!(listed(&shop), 0);
}

#[test]
fn a_refused_tab_is_set_aside_and_named() {
    let folder = Setup::started();
    let draft = |name: &str, url: &str| {
        let mut draft = crate::request::Draft::default();
        name.clone_into(&mut draft.request.name);
        url.clone_into(&mut draft.request.url);
        draft
    };
    let long = format!("http://a.test/?{}", "a".repeat(70_000));
    let big = draft("Big one", &long);
    let good = draft("Fine", "http://a.test/");
    let tabs = crate::request::store_tabs([&big, &good].into_iter(), 1);
    let store = LocalStore::new(folder.local(), Dpapi);
    store.save_tabs(&tabs).expect("saved");
    let mut setup = folder;
    tt_core::Module::on_action(&mut setup.module, crate::module::OPEN);
    setup.settle();
    let said = setup.data(|d| d.get_message()).to_string();
    let place = store.refused_tabs_path().display().to_string();
    assert!(
        said.starts_with("Not restored from last time: Big one:"),
        "{said}"
    );
    assert!(said.ends_with(&format!("Kept in {place}.")), "{said}");
    let kept = store.load_refused_tabs().value;
    assert_eq!(kept.tabs.len(), 1);
    assert_eq!(kept.tabs[0].request.url, long);
    // the list is written without it, the copy stays
    setup.window(|w| w.inner().save_tabs());
    setup.settle();
    assert_eq!(store.load_tabs().value.tabs.len(), 1);
    assert_eq!(store.load_refused_tabs().value.tabs.len(), 1);
}

#[test]
fn a_captured_value_keeps_a_command_private_and_without_follow() {
    let shop = logged_in(CaptureKeep::UntilClosed);
    shown(&shop, |r| r.headers = vec![row("X-T", "{{t}}")]);
    shop.setup.act("copy-curl", 0);
    let warning = shop.setup.data(|d| d.get_curl_warning()).to_string();
    assert!(warning.contains("captured values in clear"), "{warning}");
    shop.setup.act("dialog-confirm", 0);
    let copies = shop.setup.desktop.copies.borrow();
    let (text, private) = copies.last().expect("copied");
    assert!(text.contains(TOKEN) && !text.contains(" -L"), "{text}");
    assert!(*private);
}

#[test]
fn a_command_with_a_credential_header_from_a_variable_stays_private() {
    let mut shop = Shop::new();
    shop.collection(|c| {
        c.variables
            .push(super::trust_tests::plain("k", "zq9-from-a-variable"));
    });
    shown(&shop, |r| r.headers = vec![row("X-Goog-Api-Key", "{{k}}")]);
    shop.setup.act("copy-curl", 0);
    shop.setup.act("dialog-confirm", 0);
    let copies = shop.setup.desktop.copies.borrow();
    let (text, private) = copies.last().expect("copied");
    // the header is a credential by its name, so its value is not written
    assert!(!text.contains("zq9-from-a-variable"), "{text}");
    assert!(*private);
}

#[test]
fn an_export_above_the_import_limit_says_so() {
    let mut shop = Shop::new();
    let root = shop.dir.root().to_owned();
    shop.collection(|c| c.headers = vec![row("X-Big", &"v".repeat(1024 * 1024))]);
    let note = |shop: &Shop| {
        shop.setup.window(|w| w.inner().open_export(&root));
        shop.setup.settle();
        let ui = shop.setup.ui();
        let transfer = ui.global::<crate::ui::TransferData<'_>>();
        let note = transfer.get_export_note().to_string();
        shop.setup.act("exp-cancel", 0);
        note
    };
    const WARNING: &str = "This file is larger than TinyToys can import again.";
    assert!(!note(&shop).contains(WARNING));
    for number in 0..18 {
        shop.write_request(&format!("r{number}.toml"), "{{base}}/x");
    }
    shop.refocus();
    let said = note(&shop);
    assert!(said.contains(WARNING), "{said}");
}
