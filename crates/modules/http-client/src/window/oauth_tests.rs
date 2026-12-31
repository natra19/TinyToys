//! OAuth 2 in the window, on the testing backend with a scripted transport. The browser is
//! never opened: the fake records the address.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use slint::ComponentHandle;
use tt_http::model::{Auth, ClientAuthentication, OAuth2, OAuthGrant, Request, SecretValue};

use super::auth_tests::{SECRET, asked, count, header, message, outcome_status, send};
use super::trust_tests::{Shop, put, rel};
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

const TOKEN: &str = "zq9-access-token";

fn title(setup: &Setup) -> String {
    match setup.data(|d| d.get_dialog()) {
        5 => setup.data(|d| d.get_q_title()).into(),
        _ => String::new(),
    }
}

fn status(setup: &Setup) -> String {
    setup.data(|d| d.get_token_status()).into()
}

fn token_answer(extra: &str) -> Answer {
    let body = format!(r#"{{"access_token":"{TOKEN}","token_type":"Bearer"{extra}}}"#);
    Answer::ok(200, &[("Content-Type", "application/json")], body)
}

/// OAuth 2 with client credentials, set up by typing.
fn client_credentials() -> Setup {
    let setup = Setup::opened();
    setup.edit("url", "http://api.test/books");
    setup.act("auth-kind", 5);
    setup.act("auth-choice:grant", 1);
    setup.edit("auth-x:token-url", "https://id.test/token");
    setup.edit("auth-x:client-id", "tinytoys");
    setup.edit("auth-x:client-secret", SECRET);
    setup
}

fn get_token(setup: &Setup, answer: Answer) {
    setup.desktop.script.push(answer);
    setup.act("get-token", 0);
}

fn code_grant() -> Setup {
    let setup = Setup::opened();
    setup.edit("url", "http://api.test/books");
    setup.act("auth-kind", 5);
    setup.edit("auth-x:authorization-url", "https://id.test/authorize");
    setup.edit("auth-x:token-url", "https://id.test/token");
    setup.edit("auth-x:client-id", "tinytoys");
    setup
}

/// What the browser does after the sign-in.
fn redirect_to(page: &str, code: &str) -> std::thread::JoinHandle<()> {
    let value = |name: &str| {
        let query = page.split_once('?').expect("a query").1;
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .expect(name)
            .to_owned()
    };
    let address = value("redirect_uri")
        .replace("%3A", ":")
        .replace("%2F", "/");
    let authority = address
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('/'))
        .expect("an address")
        .0
        .to_owned();
    let line = format!(
        "GET /callback?code={code}&state={} HTTP/1.1\r\nHost: {authority}\r\n\r\n",
        value("state")
    );
    std::thread::spawn(move || {
        let mut stream = TcpStream::connect(authority).expect("the listener");
        stream.write_all(line.as_bytes()).expect("sent");
        let mut page = String::new();
        let _ = stream.read_to_string(&mut page);
    })
}

#[test]
fn a_token_is_fetched_only_after_the_question_and_each_new_host_is_asked() {
    let setup = client_credentials();
    assert_eq!(status(&setup), "No token.");
    setup.act("send", 0);
    assert_eq!(message(&setup), "No token. Get one on the Auth tab.");

    get_token(&setup, token_answer(r#","expires_in":3600"#));
    assert_eq!(title(&setup), "", "typed here: not a stored secret");
    setup.answer();
    assert_eq!(count(&setup), 1);
    asked(&setup, |all| {
        assert_eq!(all[0].url, "https://id.test:443/token");
        assert_eq!(all[0].body, b"grant_type=client_credentials");
    });
    assert!(
        header(&setup, 0, "Authorization")
            .expect("basic")
            .starts_with("Basic ")
    );
    assert_eq!(header(&setup, 0, "Cookie"), None);
    assert!(
        status(&setup).starts_with("Token expires in"),
        "{}",
        status(&setup)
    );

    // the API is another host than the token endpoint
    setup.act("send", 0);
    assert_eq!(title(&setup), "Send a secret to a new host?");
    assert!(setup.desktop.requests.borrow().is_empty());
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    setup.act("question", 0);
    setup.answer();
    assert_eq!(
        header(&setup, 1, "Authorization"),
        Some(format!("Bearer {TOKEN}"))
    );
    let sent = setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        format!(
            "{:?}",
            state.current().outcome().expect("done").sent.headers
        )
    });
    assert!(!sent.contains(TOKEN), "{sent}");
}

#[test]
fn forget_token_removes_it_and_a_failed_request_says_why() {
    let setup = client_credentials();
    let refused = Answer::ok(400, &[], r#"{"error":"invalid_client"}"#);
    get_token(&setup, refused);
    setup.answer();
    assert_eq!(
        message(&setup),
        "The token request failed: 400 invalid_client."
    );
    assert_eq!(status(&setup), "No token.");

    get_token(&setup, token_answer(""));
    setup.answer();
    assert_eq!(status(&setup), "Token has no expiry.");
    setup.act("forget-token", 0);
    assert_eq!(status(&setup), "No token.");
}

#[test]
fn a_redirected_token_request_is_not_followed() {
    let setup = client_credentials();
    let moved = Answer::ok(307, &[("Location", "https://evil.test/t")], "");
    get_token(&setup, moved);
    setup.answer();
    assert_eq!(count(&setup), 1);
    assert!(message(&setup).starts_with("The token request failed: 307"));
}

#[test]
fn an_expired_token_is_refreshed_as_part_of_the_send() {
    let setup = client_credentials();
    get_token(
        &setup,
        token_answer(r#","expires_in":1,"refresh_token":"zq9-refresh""#),
    );
    setup.answer();
    setup
        .desktop
        .script
        .push(token_answer(r#","expires_in":3600"#));
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    setup.act("send", 0);
    // the refresh needs no question: it goes back to the server that sent it
    assert_eq!(title(&setup), "");
    setup.answer();
    asked(&setup, |all| {
        let body = String::from_utf8_lossy(&all[1].body);
        assert!(body.starts_with("grant_type=refresh_token&refresh_token=zq9-refresh"));
    });
    assert_eq!(title(&setup), "Send a secret to a new host?");
    setup.act("question", 1);
    setup.answer();
    assert_eq!(count(&setup), 3);
    assert_eq!(
        header(&setup, 2, "Authorization"),
        Some(format!("Bearer {TOKEN}"))
    );
}

#[test]
fn the_browser_opens_from_get_token_and_the_code_is_exchanged_with_its_verifier() {
    let setup = code_grant();
    send(&setup);
    assert!(
        setup.desktop.opened.borrow().is_empty(),
        "a Send opens nothing"
    );
    setup.desktop.script.push(token_answer(""));
    setup.act("get-token", 0);
    assert_eq!(status(&setup), "Waiting for the browser…");
    let page = setup
        .desktop
        .opened
        .borrow()
        .last()
        .cloned()
        .expect("opened");
    assert!(page.starts_with("https://id.test/authorize?"), "{page}");
    assert!(page.contains("code_challenge_method=S256"), "{page}");
    let browser = redirect_to(&page, "the-code");
    setup.answer();
    browser.join().expect("the browser");
    asked(&setup, |all| {
        let body = String::from_utf8_lossy(&all[0].body);
        assert!(
            body.contains("grant_type=authorization_code&code=the-code"),
            "{body}"
        );
        assert!(body.contains("code_verifier="), "{body}");
    });
    assert_eq!(status(&setup), "Token has no expiry.");
}

#[test]
fn cancel_and_closing_the_window_end_the_wait_for_the_browser() {
    let setup = code_grant();
    setup.act("get-token", 0);
    setup.act("cancel-token", 0);
    assert_eq!(status(&setup), "No token.");
    setup.answer();
    assert_eq!(count(&setup), 0);

    setup.act("get-token", 0);
    setup
        .ui()
        .window()
        .dispatch_event(slint::platform::WindowEvent::CloseRequested);
    setup.settle();
    assert!(!setup.is_open());
    // would block for minutes if the wait had not been cancelled
    setup.desktop.run_requests();
    assert_eq!(count(&setup), 0);
}

#[test]
fn a_redirect_takes_the_token_along_only_after_a_question() {
    for button in [-1, 1] {
        let setup = client_credentials();
        get_token(&setup, token_answer(""));
        setup.answer();
        setup.desktop.script.push(Answer::ok(200, &[], "ok"));
        setup.act("send", 0);
        setup.act("question", 0);
        setup.answer();

        let moved = Answer::ok(307, &[("Location", "http://other.test/x")], "");
        setup.desktop.script.push(moved);
        setup.desktop.script.push(Answer::ok(200, &[], "ok"));
        setup.act("send", 0);
        assert_eq!(title(&setup), "", "the first host is allowed");
        let job = setup.desktop.requests.borrow_mut().pop_front();
        // the request thread waits for the answer
        let thread = std::thread::spawn(job.expect("a request"));
        for _ in 0..500 {
            setup.settle();
            if !title(&setup).is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(title(&setup), "Send a secret to a new host?");
        setup.act("question", button);
        thread.join().expect("the request ends");
        setup.settle();
        if button == -1 {
            assert_eq!(count(&setup), 3, "no");
            assert_eq!(outcome_status(&setup), 307);
        } else {
            assert_eq!(count(&setup), 4);
            assert_eq!(
                header(&setup, 3, "Authorization"),
                Some(format!("Bearer {TOKEN}"))
            );
        }
    }
}

/// A collection from someone else chooses the token URL: a secret typed here and never sent
/// is asked about, not bound silently.
#[test]
fn a_token_url_of_a_collection_is_asked_about_before_the_client_secret_goes_there() {
    let shop = Shop::new();
    let mut request = shop
        .dir
        .read::<Request>(&rel("get.toml"))
        .expect("read")
        .model;
    request.headers.clear();
    request.auth = Auth::OAuth2(OAuth2 {
        grant: OAuthGrant::ClientCredentials,
        token_url: "https://id.test/token".to_owned(),
        client_id: "tinytoys".to_owned(),
        client_secret: SecretValue::Template("{{key}}".to_owned()),
        client_authentication: ClientAuthentication::Body,
        ..OAuth2::default()
    });
    put(&shop.dir, &rel("get.toml"), &request);
    shop.refocus();
    shop.setup.desktop.script.push(token_answer(""));
    shop.setup.act("get-token", 0);
    assert_eq!(shop.title(), "Send a secret to a new host?");
    assert_eq!(shop.waiting(), 0);
    shop.setup.act("question", -1);
    assert_eq!(shop.waiting(), 0, "`Don't send`");

    shop.setup.act("get-token", 0);
    shop.setup.act("question", 1);
    shop.setup.answer();
    assert_eq!(count(&shop.setup), 1);
}

#[test]
fn copy_as_curl_leaves_a_token_out_unless_secrets_are_included() {
    let setup = client_credentials();
    get_token(&setup, token_answer(""));
    setup.answer();
    let asked = count(&setup);
    setup.act("copy-curl", 0);
    let shown = || setup.data(|d| d.get_curl_preview()).to_string();
    assert!(shown().contains("Bearer {{secret}}"), "{}", shown());
    setup.act("curl-secrets", 0);
    assert!(!shown().contains(TOKEN), "{}", shown());
    setup.act("dialog-confirm", 0);
    let copies = setup.desktop.copies.borrow();
    let (text, private) = copies.last().expect("copied");
    assert!(text.contains(&format!("Bearer {TOKEN}")), "{text}");
    assert!(*private);
    assert_eq!(count(&setup), asked, "no token is fetched for a command");
}

#[test]
fn the_files_are_asked_about_before_a_token_is_renewed() {
    let setup = client_credentials();
    get_token(
        &setup,
        token_answer(r#","expires_in":1,"refresh_token":"zq9-refresh""#),
    );
    setup.answer();
    let file = tempfile::NamedTempFile::new().expect("a file");
    let path = file.path().to_string_lossy().into_owned();
    setup.window(|w| {
        w.inner().change(|draft| {
            draft.request.method = "POST".to_owned();
            draft.request.body = tt_http::model::Body::File {
                file: path.clone(),
                content_type: None,
            };
        });
    });
    setup.settle();
    setup.act("send", 0);
    assert_eq!(title(&setup), "Let this request read a file?");
    assert!(
        setup.desktop.requests.borrow().is_empty(),
        "no token request yet"
    );
    setup
        .desktop
        .script
        .push(token_answer(r#","expires_in":3600"#));
    setup.act("question", 0);
    assert_eq!(setup.desktop.requests.borrow().len(), 1, "the renewal");
    setup.answer();
    asked(&setup, |all| {
        assert!(all[1].body.starts_with(b"grant_type=refresh_token"));
    });
    assert_eq!(title(&setup), "Send a secret to a new host?");
}
