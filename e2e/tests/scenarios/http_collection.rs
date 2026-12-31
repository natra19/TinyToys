//! HC-03 headers and auth from a folder, HC-04 environments and a missing value, HC-05 a
//! captured token used by the next request.

use e2e::{Desk, wait_until};
use tt_win::input::Modifiers;

use crate::common::{VK_ENTER, VK_ESCAPE, wait_name};
use crate::http_server::{Server, TOKEN};
use crate::http_support::*;

const KEY_E: u16 = 0x45;
const VK_DOWN: u16 = 0x28;

#[test]
#[ignore = "uses the real desktop"]
fn hc03_folder_header_and_auth_are_inherited() {
    let Some(desk) = Desk::acquire("HC-03") else {
        return;
    };
    let server = Server::start();
    let (name, mut text) = collection_file("TT-HC03");
    text.push_str("[[variables]]\nname = \"who\"\nvalue = \"folder-test\"\n");
    let folder = "format = 1\nname = \"books\"\n\
         [auth]\ntype = \"basic\"\nuser_name = \"tt-folder\"\npassword = \"TT-HC03\"\n\
         [[headers]]\nname = \"X-TT-Folder\"\nvalue = \"{{who}}\"\n";
    let files = [
        (name, text),
        ("books/folder.toml", folder.to_owned()),
        request("books/inherit.toml", "inherit", &server.url("/ok"), ""),
    ];
    let app = launch("HC-03", &files, None, &["books"]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };

    open_request(&desk, &window, "GET inherit", "/ok");
    send(&desk, &window);
    wait_status(&window, "200 OK");
    let request = server.seen().remove(0);
    assert_eq!(request.header("x-tt-folder"), Some("folder-test"));
    let expected = format!("Basic {}", base64(b"tt-folder:TT-HC03"));
    assert_eq!(request.header("authorization"), Some(&*expected));
}

fn environment(file: &'static str, name: &str, base: &str) -> File {
    let text = format!(
        "format = 1\nname = \"{name}\"\n\
         [[variables]]\nname = \"base\"\nvalue = \"{base}\"\n\
         [[variables]]\nname = \"who\"\nvalue = \"{name}\"\n"
    );
    (file, text)
}

#[test]
#[ignore = "uses the real desktop"]
fn hc04_environments_and_a_missing_value() {
    let Some(desk) = Desk::acquire("HC-04") else {
        return;
    };
    let server = Server::start();
    let base = server.url("");
    let header =
        |name: &str, value: &str| format!("[[headers]]\nname = \"{name}\"\nvalue = \"{value}\"\n");
    let files = [
        collection_file("TT-HC04"),
        environment("environments/local.toml", "local", &base),
        environment("environments/other.toml", "other", &base),
        request(
            "who.toml",
            "who",
            "{{base}}/who",
            &header("X-TT-Who", "{{who}}"),
        ),
        request(
            "missing.toml",
            "missing",
            "{{base}}/missing",
            &header("X-TT-Missing", "{{nope}}"),
        ),
    ];
    let app = launch("HC-04", &files, Some("local"), &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };

    open_request(&desk, &window, "GET who", "/who");
    send(&desk, &window);
    wait_status(&window, "200 OK");
    assert_eq!(server.seen()[0].header("x-tt-who"), Some("local"));

    // the picker, and the next environment in it
    window.press(&desk, Modifiers::CTRL, KEY_E);
    wait_until("the picker's menu to open", || {
        window.try_element("http-env-menu").is_some()
    });
    window.press(&desk, Modifiers::NONE, VK_DOWN);
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_until("the other environment to be chosen", || {
        window.item("Environment").value().as_deref() == Some("other")
    });
    send(&desk, &window);
    wait_until("the second request", || server.seen().len() == 2);
    assert_eq!(server.seen()[1].header("x-tt-who"), Some("other"));

    open_request(&desk, &window, "GET missing", "/missing");
    send(&desk, &window);
    wait_name(&window, "http-dlg-title", "Send with a missing value?");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_until("the question to close", || {
        window.try_element("http-dlg-title").is_none()
    });
    let_pass();
    assert_eq!(server.seen().len(), 2, "sent without the value");
}

#[test]
#[ignore = "uses the real desktop"]
fn hc05_a_captured_token_is_used_by_the_next_request() {
    let Some(desk) = Desk::acquire("HC-05") else {
        return;
    };
    let server = Server::start();
    let capture = "[[captures]]\nfrom = \"json\"\npath = \"$.token\"\nvariable = \"token\"\n";
    let header = "[[headers]]\nname = \"X-TT-Token\"\nvalue = \"{{token}}\"\n";
    let files = [
        collection_file("TT-HC05"),
        request("login.toml", "login", &server.url("/login"), capture),
        request("use.toml", "use", &server.url("/use"), header),
    ];
    let app = launch("HC-05", &files, None, &[]);
    let Some(window) = open_window(&desk, &app) else {
        return;
    };

    open_request(&desk, &window, "GET login", "/login");
    send(&desk, &window);
    wait_status(&window, "200 OK");
    open_request(&desk, &window, "GET use", "/use");
    send(&desk, &window);
    wait_until("the second request", || server.seen().len() == 2);
    assert_eq!(server.seen()[1].header("x-tt-token"), Some(TOKEN));
}
