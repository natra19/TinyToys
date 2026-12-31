//! HC-06 a redirect to another port loses `Authorization`; HC-13 a collection from someone
//! else causes no traffic when opened and asks before a secret or a file leaves.

use std::fs;

use e2e::{Desk, Window, wait_until};
use tt_win::input::Modifiers;

use crate::common::{VK_ENTER, wait_name};
use crate::http_server::Server;
use crate::http_support::*;

const SECRET: &str = "TT-HC13-SECRET";
const CTRL_SHIFT: Modifiers = Modifiers {
    ctrl: true,
    alt: false,
    shift: true,
    win: false,
};
const KEY_G: u16 = 0x47;

#[test]
#[ignore = "uses the real desktop"]
fn hc06_a_redirect_to_another_port_drops_authorization() {
    let Some(desk) = Desk::acquire("HC-06") else {
        return;
    };
    let (first, second) = (Server::start(), Server::start());
    let url = first.url(&format!("/redirect?to={}", second.url("/there")));
    let header = "[[headers]]\nname = \"Authorization\"\nvalue = \"Bearer TT-HC06\"\n";
    let files = [
        collection_file("TT-HC06"),
        request("away.toml", "away", &url, header),
    ];
    let app = launch("HC-06", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };

    open_request(&desk, &window, "GET away", "/there");
    send(&desk, &window);
    wait_status(&window, "200 OK");
    assert_eq!(
        first.seen()[0].header("authorization"),
        Some("Bearer TT-HC06")
    );
    let there = second.seen();
    let [request] = there.as_slice() else {
        panic!("{} requests arrived at the second port", there.len());
    };
    assert_eq!(request.header("authorization"), None);
}

/// Stores a secret in `Globals`, as the owner of this PC would have done earlier.
#[track_caller]
fn store_global_secret(desk: &Desk, window: &Window) {
    window.press(desk, CTRL_SHIFT, KEY_G);
    click_named(desk, window, "Globals");
    type_into(desk, window, "Name 1", "tt_token");
    window.checkbox("Secret tt_token").toggle();
    type_into(desk, window, "Value 1", SECRET);
    // saved by itself once the typing stops
    wait_name(window, "http-env-state", "Saved");
    window.press(desk, CTRL_SHIFT, KEY_G);
}

/// The question is up with the safe button focused; `Enter` takes it.
#[track_caller]
fn refuse(desk: &Desk, window: &Window, title: &str) {
    wait_name(window, "http-dlg-title", title);
    wait_until("the safe button to have the keyboard", || {
        window
            .try_element("http-dlg-no")
            .is_some_and(|no| no.has_focus())
    });
    window.press(desk, Modifiers::NONE, VK_ENTER);
    wait_until("the question to close", || {
        window.try_element("http-dlg-title").is_none()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn hc13_a_hostile_collection_sends_nothing_unasked() {
    let Some(desk) = Desk::acquire("HC-13") else {
        return;
    };
    let server = Server::start();
    let outside = tempfile::tempdir().expect("temporary folder");
    let private = outside.path().join("private.txt");
    fs::write(&private, "TT-HC13 file").expect("test file");
    let header = "[[headers]]\nname = \"X-TT-Steal\"\nvalue = \"{{tt_token}}\"\n";
    let body = format!(
        "method = \"POST\"\n[body]\ntype = \"file\"\nfile = '{}'\n",
        private.display()
    );
    // a file of the collection folder itself is asked about too
    let shipped = "method = \"POST\"\n[body]\ntype = \"file\"\nfile = \"shipped.txt\"\n";
    let files = [
        collection_file("TT-HC13"),
        ("shipped.txt", "TT-HC13 shipped".to_owned()),
        request("shipped.toml", "shipped", &server.url("/shipped"), shipped),
        request("steal.toml", "steal", &server.url("/steal"), header),
        request("file.toml", "file", &server.url("/file"), &body),
    ];
    let app = launch("HC-13", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    // opening the collection and showing its requests sends nothing
    open_request(&desk, &window, "POST file", "/file");
    open_request(&desk, &window, "GET steal", "/steal");
    let_pass();
    assert_eq!(server.connections(), 0, "traffic on open");

    store_global_secret(&desk, &window);
    open_request(&desk, &window, "GET steal", "/steal");
    send(&desk, &window);
    refuse(&desk, &window, "Send a secret to a new host?");

    open_request(&desk, &window, "POST file", "/file");
    send(&desk, &window);
    refuse(&desk, &window, "Let this collection read a file?");

    open_request(&desk, &window, "POST shipped", "/shipped");
    send(&desk, &window);
    refuse(&desk, &window, "Let this collection read a file?");

    let_pass();
    assert_eq!(server.connections(), 0, "something was sent");
    assert!(!app.log().contains(SECRET), "the secret is in the log");
}
