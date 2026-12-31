//! HC-01 a request typed by hand, HC-02 Basic auth masked in Sent, HC-12 the secret in no file.

use std::fs;
use std::path::Path;

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;

use crate::http_server::Server;
use crate::http_support::*;

const PASSWORD: &str = "TT-HC12-SECRET";
const KEY_S: u16 = 0x53;

#[test]
#[ignore = "uses the real desktop"]
fn hc01_send_a_typed_request() {
    let Some(desk) = Desk::acquire("HC-01") else {
        return;
    };
    let server = Server::start();
    let app = launch("HC-01", &[], None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    let url = server.url("/echo");

    window.click(&desk, "http-url");
    window.type_text(&desk, &url);
    window.click(&desk, "http-method");
    click_named(&desk, &window, "QUERY");
    window.click(&desk, "http-req-headers");
    type_into(&desk, &window, "Name 1", "X-TT-HC01");
    type_into(&desk, &window, "Value 1", "TT-HC01 header");
    window.click(&desk, "http-req-body");
    click_named(&desk, &window, "JSON");
    let body = "{\"tt\": \"HC01 \u{1ec7}\"}";
    window.click(&desk, "http-body");
    window.type_text(&desk, body);
    wait_until("the body in the editor", || {
        window.element("http-body").value().as_deref() == Some(body)
    });

    send(&desk, &window);
    wait_status(&window, "200 OK");
    let seen = server.seen();
    let [request] = seen.as_slice() else {
        panic!("{} requests arrived", seen.len());
    };
    assert_eq!(
        (request.method.as_str(), request.target.as_str()),
        ("QUERY", "/echo")
    );
    assert_eq!(request.header("x-tt-hc01"), Some("TT-HC01 header"));
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.body, body.as_bytes());
    // Pretty, with what the server echoed
    wait_until("the echo in the response", || {
        window.shows("\"seen_method\": \"QUERY\"")
    });
}

/// Every file under `folder` without `secret` in it, as UTF-8 or UTF-16.
#[track_caller]
fn assert_absent(folder: &Path, secrets: &[&str]) {
    for entry in fs::read_dir(folder).expect("folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            assert_absent(&path, secrets);
            continue;
        }
        let bytes = fs::read(&path).expect("readable");
        for secret in secrets {
            let wide: Vec<u8> = secret.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for needle in [secret.as_bytes(), &wide] {
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle),
                    "a secret is in {:?}",
                    path.file_name()
                );
            }
        }
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn hc02_and_hc12_a_secret_is_masked_and_never_in_a_file() {
    let Some(desk) = Desk::acquire("HC-12") else {
        return;
    };
    let server = Server::start();
    let auth = "[auth]\ntype = \"basic\"\nuser_name = \"tt-user\"\n";
    let files = [
        collection_file("TT-HC12"),
        request("secret.toml", "secret", &server.url("/ok"), auth),
    ];
    let mut app = launch("HC-12", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    let sent = base64(format!("tt-user:{PASSWORD}").as_bytes());
    let header = format!("Basic {sent}");

    open_request(&desk, &window, "GET secret", "/ok");
    window.click(&desk, "http-req-auth");
    type_into(&desk, &window, "Password", PASSWORD);
    send(&desk, &window);
    wait_status(&window, "200 OK");
    assert_eq!(server.seen()[0].header("authorization"), Some(&*header));

    window.click(&desk, "http-res-sent");
    wait_until("the masked header in Sent", || {
        window.shows("\u{2022}\u{2022}\u{2022}\u{2022}")
    });
    assert!(!window.shows(&sent), "Sent shows the header");
    assert!(!window.shows(PASSWORD), "Sent shows the password");

    window.press(&desk, Modifiers::CTRL, KEY_S);
    let data = app.data_dir().to_owned();
    let file = collection_folder(&data).join("secret.toml");
    wait_until("the saved request and the stored secret", || {
        fs::read_to_string(&file).is_ok_and(|text| text.contains("secret ="))
            && data.join("http").join("secrets.bin").is_file()
    });
    assert_absent(&data, &[PASSWORD, &sent]);

    // saved, the app restarted: the request is still there and still signs in
    app.restart();
    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    open_request(&desk, &window, "GET secret", "/ok");
    send(&desk, &window);
    wait_status(&window, "200 OK");
    let seen = server.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].header("authorization"), Some(&*header));
    assert_absent(&data, &[PASSWORD, &sent]);
}
