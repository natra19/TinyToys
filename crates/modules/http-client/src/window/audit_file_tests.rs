//! The security audit of 2026-12-29: the files a request names, and what Copy as cURL shows.

use slint::Model;
use tt_http::model::{Body, BodyField, FieldValue};

use super::audit_tests::shown;
use super::desktop::Reply;
use super::trust_tests::{EVIL, Shop, put, rel};
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;
use crate::request::empty_request;

/// A collection whose request sends the files `names` of its own folder.
pub(super) fn with_files(names: &[&str]) -> Shop {
    let shop = Shop::new();
    for name in names {
        std::fs::write(shop.dir.root().join(name), "PRIVATE").expect("a file");
    }
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Multipart(
            names
                .iter()
                .map(|name| BodyField {
                    name: (*name).to_owned(),
                    value: FieldValue::File((*name).to_owned()),
                    enabled: true,
                    content_type: None,
                })
                .collect(),
        );
    });
    shop
}

const READ: &str = "Let this collection read a file?";

#[test]
fn a_file_inside_the_collection_is_asked_about_once_per_host() {
    let shop = with_files(&[".env"]);
    shop.send();
    assert_eq!(shop.title(), READ);
    assert_eq!(shop.waiting(), 0);
    shop.setup.act("question", -1);
    shop.send();
    assert_eq!(shop.title(), READ, "no is not remembered");
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    assert_eq!(shop.waiting(), 1);
    shop.setup.answer();
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "", "the same file to the same host");
    shop.setup.answer();
    shop.setup.edit("url", &format!("{EVIL}/x"));
    shop.send();
    assert_eq!(shop.title(), READ, "another host");
}

/// The `File` rows of the question, as shown.
pub(super) fn files_named(shop: &Shop) -> Vec<String> {
    shop.setup.data(|d| {
        d.get_q_rows()
            .iter()
            .filter(|row| row.label == "File")
            .map(|row| row.value.into())
            .collect()
    })
}

#[test]
fn one_question_names_every_file_of_a_request() {
    let outside = tempfile::NamedTempFile::new().expect("a file");
    let far = outside.path().to_string_lossy().into_owned();
    let shop = with_files(&["a.txt", "b.txt", ".npmrc", "d.txt"]);
    let names = ["a.txt", "b.txt", ".npmrc", far.as_str()];
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Multipart(
            names
                .iter()
                .map(|name| BodyField {
                    name: "part".to_owned(),
                    value: FieldValue::File((*name).to_owned()),
                    enabled: true,
                    content_type: None,
                })
                .collect(),
        );
    });
    shop.send();
    assert_eq!(shop.title(), "Let this collection read 4 files?");
    let named = files_named(&shop);
    let ends = |at: usize, name: &str| named[at].ends_with(name);
    let far_name = outside
        .path()
        .file_name()
        .expect("a name")
        .to_string_lossy();
    // outside the collection first, then dot files, each with its folder
    assert!(ends(0, &far_name), "{named:?}");
    assert!(
        ends(1, r"\.npmrc") && ends(2, r"\a.txt") && ends(3, r"\b.txt"),
        "{named:?}"
    );
    assert!(named.iter().all(|path| path.contains(':')), "{named:?}");
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    assert_eq!(shop.title(), "");
    assert_eq!(shop.waiting(), 1);
}

#[test]
fn a_request_with_more_than_fifty_new_files_is_refused() {
    let names: Vec<String> = (0..51).map(|n| format!("f{n:02}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shop = with_files(&names[..50]);
    shop.send();
    assert_eq!(shop.title(), "Let this collection read 50 files?");
    assert_eq!(files_named(&shop).len(), 50);
    shop.setup.act("question", -1);
    let shop = with_files(&names);
    shop.send();
    assert_eq!(shop.title(), "");
    assert_eq!(shop.waiting(), 0);
    let said = shop.setup.data(|d| d.get_message()).to_string();
    assert!(
        said.contains("51 files") && said.ends_with("Nothing was sent."),
        "{said}"
    );
}

/// Answers the file dialog that is waiting.
pub(super) fn pick(shop: &Shop, path: std::path::PathBuf) {
    let token = *shop.setup.desktop.picks.borrow().last().expect("a dialog");
    shop.setup.reply(Reply::Picked {
        token,
        path: Some(path),
    });
}

pub(super) fn outside_file(shop: &Shop) -> (tempfile::NamedTempFile, String) {
    let file = tempfile::NamedTempFile::new().expect("a file");
    let path = file.path().to_string_lossy().into_owned();
    shown(shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::File {
            file: path.clone(),
            content_type: None,
        };
    });
    (file, path)
}

#[test]
fn a_picked_file_answers_for_its_request_and_no_other() {
    let shop = Shop::new();
    let (file, path) = outside_file(&shop);
    shop.setup.act("file-choose", 0);
    pick(&shop, file.path().to_path_buf());
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    assert_eq!(shop.title(), "", "picked for this request");
    shop.setup.answer();
    let mut other = empty_request();
    other.name = "Other".to_owned();
    other.url = "{{base}}/y".to_owned();
    other.method = "POST".to_owned();
    other.body = Body::File {
        file: path,
        content_type: None,
    };
    put(&shop.dir, &rel("other.toml"), &other);
    shop.refocus();
    shop.click("Other");
    shop.send();
    assert_eq!(shop.title(), READ);
}

#[test]
fn a_file_picked_in_an_unsaved_tab_is_no_answer_for_a_collection() {
    let shop = Shop::new();
    let (file, _) = outside_file(&shop);
    shop.setup.act("new-tab", 0);
    shop.setup.act("body-kind", 6);
    shop.setup.act("file-choose", 0);
    pick(&shop, file.path().to_path_buf());
    shop.click("Get");
    shop.send();
    assert_eq!(shop.title(), READ);
}

#[test]
fn files_too_large_together_are_refused_before_anything_leaves() {
    let shop = with_files(&["a.bin", "b.bin", "c.bin"]);
    let path = shop.dir.root().join("a.bin");
    shop.setup.window(|w| {
        let inner = w.inner();
        let tab = inner.state.borrow().current().key;
        let draft = inner.state.borrow().current().draft.clone();
        let scope = inner.scope();
        let mut prepared =
            crate::request::prepare::prepare(&draft, &Default::default(), &scope, false)
                .map_err(|_| ())
                .expect("prepared");
        // two files that are open already, as large as no test writes them
        for _ in 0..2 {
            prepared.files.push(crate::trust::files::Ready {
                file: std::fs::File::open(&path).expect("open"),
                length: 1_500_000_000,
                path: path.clone(),
            });
        }
        inner.gate(super::asking::Outgoing {
            tab,
            request: draft.request,
            prepared: Box::new(prepared),
            refresh: None,
        });
    });
    shop.setup.settle();
    assert_eq!(shop.title(), "");
    assert_eq!(shop.waiting(), 0);
    let said = shop.setup.data(|d| d.get_message()).to_string();
    assert_eq!(said, super::trusting::BODY_TOO_LARGE);
}

#[test]
fn the_curl_preview_holds_no_secret_however_the_shell_quotes_it() {
    const TYPED: &str = "zq9'one\"two%three&four^five";
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/x");
    setup.act("auth-kind", 3);
    setup.edit("auth-secret", TYPED);
    for shell in 0..3 {
        setup.act("copy-curl", 0);
        setup.act("curl-shell", shell);
        setup.act("curl-secrets", 0);
        let shown = setup.data(|d| d.get_curl_preview()).to_string();
        assert!(shown.contains(tt_http::mask::MASK), "{shown}");
        assert!(!shown.contains("zq9") && !shown.contains("five"), "{shown}");
        setup.act("dialog-confirm", 0);
        let copies = setup.desktop.copies.borrow().clone();
        let (text, private) = copies.last().expect("copied");
        assert!(text.contains("zq9") && *private);
    }
}
