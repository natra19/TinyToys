//! The second review of 2026-12-29: captured values, addresses and what a redirect takes along.

use slint::Model;
use tt_http::assemble::Origin;
use tt_http::capture::Captured;
use tt_http::model::{Body, BodyField, CaptureKeep, CaptureSource, FieldValue, Request};
use tt_http::store::local::LocalStore;

use super::audit_tests::{CAPTURED, logged_in, redirected, row, rule, shown};
use super::trust_tests::{EVIL, GOOD, Shop};
use crate::adapters::Dpapi;
use crate::jobs::fake::Answer;

const TOKEN: &str = "tok-3f9a2c71";
const READ: &str = "Let this collection read a file?";

fn origin(host: &str) -> Origin {
    Origin {
        https: false,
        host: host.to_owned(),
        port: 80,
    }
}

fn answered(shop: &Shop, answer: Answer) {
    shop.setup.desktop.script.push(answer);
    shop.send();
    assert_eq!(shop.title(), "");
    shop.setup.answer();
}

/// As a later response of `host` would write the variable.
fn capture_again(shop: &Shop, variable: &str, value: &str, status: bool, host: &str) {
    let key = shop.key();
    let captured = Captured {
        variable: variable.to_owned(),
        value: value.to_owned(),
        secret: false,
        status,
        from: "$.token".to_owned(),
        keep: CaptureKeep::UntilClosed,
        origin: origin(host),
    };
    shop.setup.window(|w| {
        let holder = (key.clone(), String::new());
        w.inner()
            .apply_captures(&holder, None, &[], vec![Ok(captured)]);
    });
}

fn asked_urls(shop: &Shop) -> Vec<String> {
    let asked = shop.setup.desktop.script.asked.lock().expect("asked");
    asked.iter().map(|asked| asked.url.clone()).collect()
}

fn rows(shop: &Shop) -> Vec<(String, String)> {
    shop.setup.data(|d| {
        d.get_q_rows()
            .iter()
            .map(|row| (row.label.into(), row.value.into()))
            .collect()
    })
}

#[test]
fn a_captured_cookie_belongs_to_the_hop_that_set_it() {
    for (first, second, home, away) in [
        (Some("sid=cookie-of-good"), None, GOOD, EVIL),
        (None, Some("sid=cookie-of-evil"), EVIL, GOOD),
    ] {
        let shop = Shop::new();
        shown(&shop, |r| {
            r.method = "POST".to_owned();
            r.captures = vec![rule(
                CaptureSource::Cookie,
                "sid",
                "s",
                CaptureKeep::UntilClosed,
            )];
        });
        let location = format!("{EVIL}/next");
        let mut hop = vec![("Location", location.as_str())];
        hop.extend(first.map(|cookie| ("Set-Cookie", cookie)));
        let script = &shop.setup.desktop.script;
        script.push(Answer::ok(302, &hop, ""));
        let last: Vec<_> = second
            .map(|cookie| ("Set-Cookie", cookie))
            .into_iter()
            .collect();
        answered(&shop, Answer::ok(200, &last, "ok"));

        shown(&shop, |r| r.url = format!("{home}/x?s={{{{s}}}}"));
        answered(&shop, Answer::ok(200, &[], "ok"));
        shown(&shop, |r| r.url = format!("{away}/x?s={{{{s}}}}"));
        shop.send();
        assert_eq!(shop.title(), CAPTURED, "{away}");
    }
}

#[test]
fn an_address_with_a_star_or_port_zero_is_not_sent_to() {
    let shop = Shop::new();
    for url in ["http://*:0/x", "http://good.test:0/x"] {
        shop.write_request("get.toml", url);
        shop.refocus();
        shop.send();
        assert_eq!(shop.title(), "", "{url}");
        assert_eq!(shop.waiting(), 0, "{url}");
    }
    // nothing was bound on the way: the secret still goes to its first real host
    shop.write_request("get.toml", "{{base}}/x");
    shop.refocus();
    shop.bind();
}

#[test]
fn a_value_replaced_while_a_question_is_open_is_asked_about() {
    for status in [false, true] {
        let shop = logged_in(CaptureKeep::UntilClosed);
        std::fs::write(shop.dir.root().join("a.txt"), "x").expect("a file");
        shown(&shop, |r| {
            r.method = "POST".to_owned();
            r.headers = vec![row("X-T", "{{t}}")];
            r.body = Body::File {
                file: "a.txt".to_owned(),
                content_type: None,
            };
        });
        shop.send();
        assert_eq!(shop.title(), READ);
        capture_again(&shop, "t", "200", status, "evil.test");
        shop.setup.act("question", 0);
        assert_eq!(shop.title(), CAPTURED, "status: {status}");
        assert_eq!(shop.waiting(), 0);
    }
}

#[test]
fn the_question_for_a_captured_value_says_where_it_was_read() {
    let shop = logged_in(CaptureKeep::UntilClosed);
    shown(&shop, |r| r.url = format!("{EVIL}/x?k={{{{t}}}}"));
    shop.send();
    assert_eq!(shop.title(), CAPTURED);
    let rows = rows(&shop);
    assert_eq!(rows[0], ("Value".to_owned(), "t".to_owned()));
    assert_eq!(
        rows[1],
        (
            "Captured from".to_owned(),
            "$.token · http://good.test".to_owned()
        )
    );
}

#[test]
fn an_allowed_host_outlives_the_captured_value_but_not_its_server() {
    let mut shop = logged_in(CaptureKeep::UntilClosed);
    let away = |r: &mut Request| r.url = format!("{EVIL}/x?k={{{{t}}}}");
    shown(&shop, away);
    shop.send();
    assert_eq!(shop.title(), CAPTURED);
    shop.setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    shop.setup.act("question", 0);
    shop.setup.answer();
    let restart = |shop: &Shop| {
        shop.setup.window(|w| {
            w.inner().local.lock().session = Default::default();
        });
    };
    // after a restart the same server gives another value
    restart(&shop);
    capture_again(&shop, "t", "tok-of-the-next-day", false, "good.test");
    answered(&shop, Answer::ok(200, &[], "ok"));
    // it is on disk, without the value
    let kept = LocalStore::new(shop.setup.local(), Dpapi)
        .load_secrets()
        .value;
    let name = tt_http::store::local::SecretName::Captured {
        environment: String::new(),
        name: "t".to_owned(),
    };
    let key = shop.key();
    assert_eq!(
        kept.captured_hosts(&key, &name, "http://good.test:80"),
        ["http://evil.test:80"]
    );
    assert!(kept.value(&key, &name).is_none());

    capture_again(&shop, "t", "tok-of-another-server", false, "other.test");
    shop.send();
    assert_eq!(shop.title(), CAPTURED);
    shop.setup.act("question", -1);
    tt_core::Module::on_action(&mut shop.setup.module, crate::module::FORGET_ALLOWED);
    shop.setup.settle();
    capture_again(&shop, "t", TOKEN, false, "good.test");
    shop.send();
    assert_eq!(shop.title(), CAPTURED);
}

#[test]
fn a_short_captured_value_is_followed_in_what_was_built_from_it_and_not_found_by_chance() {
    let shop = Shop::new();
    shown(&shop, |r| {
        r.captures = vec![rule(
            CaptureSource::Json,
            "$.id",
            "id",
            CaptureKeep::UntilClosed,
        )];
    });
    answered(&shop, Answer::ok(200, &[], r#"{"id":"5"}"#));
    shown(&shop, |r| r.url = "{{base}}/x?k={{id}}".to_owned());
    let signed = format!("{EVIL}/file?expires=1555&sig=a5b5");
    assert!(!redirected(&shop, 302, &signed, -1), "a 5 in an address");
    let followed = asked_urls(&shop);
    assert!(
        followed.iter().any(|url| url.ends_with("a5b5")),
        "{followed:?}"
    );
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Text(tt_http::model::TextBody {
            text: "id={{id}}".to_owned(),
            content_type: None,
        });
    });
    assert!(redirected(&shop, 307, &format!("{EVIL}/z"), -1), "a body");
}

#[test]
fn a_secret_in_a_parts_content_type_is_asked_about_on_a_redirect() {
    let shop = Shop::new();
    shown(&shop, |r| {
        r.method = "POST".to_owned();
        r.body = Body::Multipart(vec![BodyField {
            name: "part".to_owned(),
            value: FieldValue::Text("x".to_owned()),
            enabled: true,
            content_type: Some("text/{{key}}".to_owned()),
        }]);
    });
    assert!(redirected(&shop, 307, &format!("{EVIL}/z"), 2));
}
