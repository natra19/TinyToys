//! HC-07 a running request is cancelled by `Esc`, by closing and by switching the tool off;
//! HC-09 a self-signed certificate is refused until checking is turned off for that request.

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;

use crate::common::VK_ESCAPE;
use crate::http_server::Server;
use crate::http_support::*;

#[test]
#[ignore = "uses the real desktop"]
fn hc07_cancel_close_and_off() {
    let Some(desk) = Desk::acquire("HC-07") else {
        return;
    };
    let server = Server::start();
    let files = [
        collection_file("TT-HC07"),
        request("slow.toml", "slow", &server.url("/delay"), ""),
    ];
    let app = launch("HC-07", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    // the connection closing is the proof that no request thread waits on
    let running = |count: usize| {
        wait_until("the request to arrive", || server.seen().len() == count);
    };
    let given_up = |count: usize| {
        wait_until("the connection to be closed", || server.given_up() == count);
    };

    open_request(&desk, &window, "GET slow", "/delay");
    send(&desk, &window);
    wait_status(&window, "Waiting");
    running(1);
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_status(&window, "Cancelled.");
    given_up(1);

    send(&desk, &window);
    running(2);
    window.close();
    wait_until("the window to close", || window_of(&app).is_none());
    given_up(2);

    let Some(window) = open_window(&desk, &app) else {
        return;
    };
    open_request(&desk, &window, "GET slow", "/delay");
    send(&desk, &window);
    running(3);
    let settings = app.open_settings();
    settings.element("switch-http-client").toggle();
    wait_until("no window with the tool off", || window_of(&app).is_none());
    given_up(3);
}

#[test]
#[ignore = "uses the real desktop"]
fn hc09_a_self_signed_certificate_is_refused() {
    let Some(desk) = Desk::acquire("HC-09") else {
        return;
    };
    let server = Server::start_tls();
    let files = [
        collection_file("TT-HC09"),
        request("one.toml", "one", &server.url("/one"), ""),
        request("two.toml", "two", &server.url("/two"), ""),
    ];
    let app = launch("HC-09", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };

    open_request(&desk, &window, "GET one", "/one");
    send(&desk, &window);
    wait_status(&window, "Certificate not trusted");
    assert!(
        server.seen().is_empty(),
        "a request reached a refused server"
    );

    window.click(&desk, "http-turn-off-check");
    wait_until("the badge", || {
        window.shows("Certificate not checked") || window.shows("Unchecked")
    });
    send(&desk, &window);
    wait_status(&window, "200 OK");
    assert_eq!(server.seen().len(), 1);

    // the exception is for that request only
    open_request(&desk, &window, "GET two", "/two");
    send(&desk, &window);
    wait_status(&window, "Certificate not trusted");
    assert_eq!(server.seen().len(), 1);
}
