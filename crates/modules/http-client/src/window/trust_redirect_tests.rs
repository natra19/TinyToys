//! Redirects, and files that would leave the collection.

use std::time::Duration;

use tt_http::model::Request;

use super::trust_tests::{ASKS, EVIL, Shop, put, rel};
use crate::jobs::fake::Answer;

/// The request thread waits for the answer, so it runs beside the test.
fn redirected(button: i32) -> (Shop, bool) {
    let shop = Shop::new();
    shop.bind();
    // a secret header is left behind by itself; a secret in the body is asked about
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.body = tt_http::model::Body::Text(tt_http::model::TextBody {
        text: "key={{key}}".to_owned(),
        content_type: None,
    });
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    let script = &shop.setup.desktop.script;
    let location = format!("{EVIL}/z");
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
    let asked = shop.title() == ASKS;
    if asked {
        shop.setup.act("question", button);
    }
    thread.join().expect("the request ends");
    shop.setup.settle();
    (shop, asked)
}

#[test]
fn a_redirect_to_another_host_asks_and_no_stops_it() {
    for button in [-1, 2] {
        let (shop, asked) = redirected(button);
        assert!(asked);
        assert_eq!(
            shop.setup.desktop.script.asked.lock().expect("asked").len(),
            2
        );
    }
}

#[test]
fn a_redirect_that_is_allowed_goes_on() {
    let (shop, asked) = redirected(1);
    assert!(asked);
    assert_eq!(
        shop.setup.desktop.script.asked.lock().expect("asked").len(),
        3
    );
}

#[test]
fn a_file_outside_the_collection_is_asked_about() {
    let shop = Shop::new();
    let outside = tempfile::NamedTempFile::new().expect("file");
    let path = outside.path().to_string_lossy().into_owned();
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.method = "POST".to_owned();
    request.headers.clear();
    request.body = tt_http::model::Body::File {
        file: path,
        content_type: None,
    };
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    shop.send();
    assert_eq!(shop.title(), "Let this collection read a file?");
    assert_eq!(shop.waiting(), 0);
    shop.setup.act("question", -1);
    assert_eq!(shop.waiting(), 0);
}

#[test]
fn a_redirect_leaves_a_secret_header_behind() {
    let shop = Shop::new();
    shop.bind();
    let location = format!("{EVIL}/z");
    let script = &shop.setup.desktop.script;
    script.push(Answer::ok(302, &[("Location", location.as_str())], ""));
    script.push(Answer::ok(200, &[], "ok"));
    shop.send();
    shop.setup.answer();
    assert!(shop.sent_secret(1));
    assert!(!shop.sent_secret(2));
}
