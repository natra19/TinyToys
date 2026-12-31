//! What the review of the window found about what is sent, kept and forgotten, each as a
//! test.

// a lock guard has to end before the window it borrows from
#![allow(clippy::let_and_return)]

use std::time::{Duration, Instant};

use slint::Model;
use tt_http::cookies::JarKey;
use tt_http::model::{Body, BodyField, Collection, FieldValue, Request};
use tt_http::store::Expected;
use tt_http::store::local::{SecretName, Source};
use tt_http::store::trust::CollectionKey;

use super::trust_tests::{EVIL, GOOD, Shop, put, rel};
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

pub(super) const STREAM: &[(&str, &str)] = &[("Content-Type", "text/event-stream")];

pub(super) fn start(setup: &Setup) -> std::thread::JoinHandle<()> {
    setup.act("send", 0);
    let job = setup.desktop.requests.borrow_mut().pop_front();
    std::thread::spawn(job.expect("a request"))
}

pub(super) fn until(setup: &Setup, what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
        setup.window(|w| w.inner().sync());
        setup.settle();
    }
}

fn root(shop: &Shop) -> std::path::PathBuf {
    shop.setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        let found = state.current().draft.collection.clone().expect("open");
        found
    })
}

#[test]
fn a_redirect_with_several_files_names_them_all_before_any_leaves() {
    let shop = Shop::new();
    let names = ["a.txt", "private.key", "c.bin", "d.bin"];
    for name in names {
        std::fs::write(shop.dir.root().join(name), name).expect("a file");
    }
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.headers.clear();
    request.body = Body::Multipart(
        names
            .iter()
            .map(|name| BodyField {
                name: (*name).to_owned(),
                value: FieldValue::File((*name).to_owned()),
                content_type: None,
                enabled: true,
            })
            .collect(),
    );
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    let location = format!("{EVIL}/z");
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(307, &[("Location", location.as_str())], ""));
    shop.send();
    assert_eq!(shop.title(), "Let this collection read 4 files?");
    shop.setup.act("question", 0);
    let job = shop.setup.desktop.requests.borrow_mut().pop_front();
    let thread = std::thread::spawn(job.expect("a request"));
    until(&shop.setup, "no question", || !shop.title().is_empty());
    assert_eq!(shop.title(), "Send 4 files to a new host?");
    let named: Vec<String> = shop.setup.data(|d| {
        d.get_q_rows()
            .iter()
            .filter(|row| row.label == "File")
            .map(|row| row.value.into())
            .collect()
    });
    assert_eq!(named.len(), 4, "{named:?}");
    assert!(
        named.iter().any(|path| path.ends_with("private.key")),
        "{named:?}"
    );
    shop.setup.act("question", -1);
    thread.join().expect("the request ends");
    assert_eq!(script.asked.lock().expect("asked").len(), 1);
}

#[test]
fn an_environment_takes_its_cookies_and_captures_along_and_leaves_with_them() {
    let shop = Shop::new();
    shop.environment("local", vec![]);
    shop.refocus();
    shop.setup.act("env-choose", 0);
    let key = shop.key();
    let jar = |environment: &str| JarKey::Collection {
        key: key.clone(),
        environment: environment.to_owned(),
    };
    let captured = |environment: &str| SecretName::Captured {
        environment: environment.to_owned(),
        name: "session".to_owned(),
    };
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(200, &[("Set-Cookie", "sid=1")], "ok"));
    shop.send();
    shop.setup.answer();
    let cookies = |environment: &str| {
        shop.setup.window(|w| {
            let inner = w.inner();
            let held = inner.local.lock();
            let found = held.jars.cookies(&jar(environment), 0).len();
            found
        })
    };
    let session = |environment: &str| {
        shop.setup.window(|w| {
            let inner = w.inner();
            let held = inner.local.lock();
            let found = held.session.value(&key, &captured(environment)).is_some();
            found
        })
    };
    shop.setup.window(|w| {
        let inner = w.inner();
        let mut held = inner.local.lock();
        held.session
            .set(&key, captured("local"), "v", true, Source::Typed);
    });
    assert_eq!(cookies("local"), 1);

    shop.setup.act("environments", 0);
    shop.setup.act("env-rename", 0);
    shop.setup.edit("form-name", "dev");
    shop.setup.act("form-ok", 0);
    assert_eq!((cookies("local"), cookies("dev")), (0, 1));
    assert!(session("dev") && !session("local"));
    let holder = || {
        shop.setup.window(|w| {
            let inner = w.inner();
            let state = inner.state.borrow();
            let found = state.current().holder.clone().map(|h| h.1);
            found
        })
    };
    assert_eq!(holder().as_deref(), Some("dev"));

    shop.setup.act("env-delete", 0);
    shop.setup.act("question", 0);
    assert_eq!(cookies("dev"), 0);
    assert!(!session("dev"));
    assert_eq!(holder(), None);
}

#[test]
fn forget_all_also_drops_what_is_kept_until_closed() {
    for action in [crate::module::FORGET_SECRETS, crate::module::FORGET_ALLOWED] {
        let mut setup = Setup::opened();
        let key = CollectionKey::globals();
        let name = SecretName::Captured {
            environment: String::new(),
            name: "t".to_owned(),
        };
        let origin = tt_http::assemble::Origin {
            https: true,
            host: "a.test".to_owned(),
            port: 443,
        };
        setup.window(|w| {
            let inner = w.inner();
            let mut held = inner.local.lock();
            held.session
                .set(&key, name.clone(), "v", true, Source::Server(&origin));
        });
        tt_core::Module::on_action(&mut setup.module, action);
        setup.settle();
        setup.window(|w| {
            let inner = w.inner();
            let held = inner.local.lock();
            if action == crate::module::FORGET_SECRETS {
                assert!(held.session.value(&key, &name).is_none());
            } else {
                assert!(!matches!(
                    held.session.decide(&key, &name, &origin),
                    tt_http::store::local::OriginDecision::Allowed
                ));
            }
        });
    }
}

#[test]
fn closing_a_collection_ends_the_question_and_the_request_of_its_tabs() {
    let shop = Shop::new();
    shop.bind();
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.body = Body::Text(tt_http::model::TextBody {
        text: "key={{key}}".to_owned(),
        content_type: None,
    });
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    let location = format!("{EVIL}/z");
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(307, &[("Location", location.as_str())], ""));
    let thread = start(&shop.setup);
    until(&shop.setup, "no question", || !shop.title().is_empty());
    let root = root(&shop);
    shop.setup.window(|w| w.inner().close_collection(&root));
    shop.setup.settle();
    assert_eq!(shop.title(), "");
    thread.join().expect("the request ends");
}

#[test]
fn a_collection_without_an_id_has_its_own_jar_that_is_never_written() {
    let shop = Shop::new();
    let file = rel("collection.toml");
    let mut model = shop.dir.read::<Collection>(&file).expect("read").model;
    model.id = String::new();
    model.variables = vec![];
    shop.dir
        .save(&file, &model, Expected::Overwrite)
        .expect("saved");
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.headers.clear();
    request.url = format!("{GOOD}/x");
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(
        200,
        &[("Set-Cookie", "sid=mine; Max-Age=600")],
        "",
    ));
    shop.send();
    shop.setup.answer();
    assert_eq!(shop.setup.data(|d| d.get_cookies_label()), "Cookies 1");
    let unsaved = shop.setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        let found = held.jars.cookies(&JarKey::Unsaved, 0).len();
        found
    });
    assert_eq!(unsaved, 0);
    let written = std::fs::read(shop.setup.local().join("cookies.bin"));
    let stored = shop.setup.window(|w| {
        let inner = w.inner();
        let held = inner.local.lock();
        String::from_utf8_lossy(&held.jars.encode().expect("encoded")).into_owned()
    });
    assert!(!stored.contains("mine"), "{stored} {}", written.is_ok());
}

#[test]
fn what_is_no_port_leaves_the_redirect_port_as_it_was() {
    let setup = Setup::opened();
    setup.act("auth-kind", 5);
    let port = || {
        setup.window(|w| {
            let inner = w.inner();
            let state = inner.state.borrow();
            let found = match &state.current().draft.request.auth {
                tt_http::model::Auth::OAuth2(o) => o.redirect_port,
                _ => None,
            };
            found
        })
    };
    setup.edit("auth-x:redirect-port", "8080");
    setup.edit("auth-x:redirect-port", "8080x");
    assert_eq!(port(), Some(8080));
    setup.edit("auth-x:redirect-port", "808000");
    assert_eq!(port(), Some(8080));
    setup.edit("auth-x:redirect-port", "");
    assert_eq!(port(), None);
}

#[test]
fn files_over_the_limit_together_are_refused_with_the_limit() {
    let mut draft = crate::request::Draft::default();
    "http://a.test/u".clone_into(&mut draft.request.url);
    let field = |name: &str| BodyField {
        name: name.to_owned(),
        value: FieldValue::File(format!("C:/{name}")),
        content_type: None,
        enabled: true,
    };
    draft.request.body = Body::Multipart(vec![field("a"), field("b")]);
    let wire =
        crate::request::prepare::assembled(&draft.request, &Default::default()).expect("assembled");
    let large = 1_500_000_000;
    let reason = super::trusting::body_refusal(&wire, &[large, large]);
    assert_eq!(reason.as_deref(), Some(super::trusting::BODY_TOO_LARGE));
    assert_eq!(super::trusting::body_refusal(&wire, &[large, 1]), None);
}
