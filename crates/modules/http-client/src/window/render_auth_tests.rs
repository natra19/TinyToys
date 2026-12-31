//! Pictures of the sign-ins (see `render_tests`). Nothing is sent beyond the scripted answers.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use slint::Model;
use tt_win::cert_store::ClientCertificate;

use super::desktop::Reply;
use super::render_collection_tests::shop;
use super::render_tests::Screen;
use crate::jobs::fake::Answer;

fn states(dark: bool) {
    let screen = Screen::new(dark);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 3);
    screen.act("auth-kind", 5);
    screen.edit(
        "auth-x:authorization-url",
        "https://id.example.com/authorize",
    );
    screen.edit("auth-x:token-url", "https://id.example.com/token");
    screen.edit("auth-x:client-id", "tinytoys-desktop");
    screen.edit("auth-x:client-secret", "not-a-real-secret");
    screen.edit("auth-x:scope", "books.read");
    screen.draw("auth-oauth");
    screen.act("get-token", 0);
    screen.draw("auth-oauth-waiting");
    screen.act("cancel-token", 0);
    screen.setup.answer();

    screen.act("auth-kind", 7);
    screen.edit("auth-x:access-key", "AKIDEXAMPLE");
    screen.edit("auth-x:secret-key", "not-a-real-key");
    screen.edit("auth-x:region", "eu-west-1");
    screen.edit("auth-x:service", "s3");
    screen.draw("auth-aws");
    screen.act("auth-kind", 6);
    screen.edit("auth-x:user-name", "ada");
    screen.edit("auth-x:password", "not-a-real-password");
    screen.draw("auth-digest");

    screen.act("auth-kind", 8);
    screen.draw("auth-certificate-none");
    *screen.setup.desktop.certificates.borrow_mut() = vec![ClientCertificate {
        thumbprint: "0f".repeat(20),
        subject: "Ada Lovelace".to_owned(),
        issuer: "Example Company CA".to_owned(),
        not_after: SystemTime::UNIX_EPOCH + Duration::from_secs(1_900_000_000),
        has_private_key: true,
    }];
    screen.act("choose-certificate", 0);
    screen.draw("auth-certificate-list");
    screen.act("form-ok", 0);
    screen.draw("auth-certificate-chosen");

    screen.act("auth-kind", 1);
    screen.send(Answer::ok(
        200,
        &[("Content-Type", "application/json")],
        r#"{"access_token":"abc","user":{"id":7}}"#,
    ));
    screen.act("pane", 1);
    screen.act("use-value", 0);
    screen.draw("use-value");
}

/// The newer sign-ins in the settings of a collection and a folder, the answer to a Digest
/// that can't be done, and the question for several files at once.
fn settings_states(dark: bool) {
    let parent = tempfile::tempdir().expect("folder");
    let dir = shop(parent.path());
    let screen = Screen::new(dark);
    screen.act("open-collection", 0);
    let token = *screen
        .setup
        .desktop
        .picks
        .borrow()
        .last()
        .expect("a dialog");
    screen.setup.reply(Reply::Picked {
        token,
        path: Some(PathBuf::from(dir.root())),
    });
    screen.settle();
    let row = |name: &str| {
        let at = screen
            .setup
            .data(|d| d.get_tree().iter().position(|row| row.name == name));
        at.map(|at| i32::try_from(at).expect("small"))
    };
    if row("Books").is_none() {
        screen.act("tree-click", 0);
    }
    screen.act("tree-menu", 0);
    screen.pick(5);
    screen.setup.data(|d| d.set_menu_open(false));
    screen.act("auth-kind", 5);
    screen.edit(
        "auth-x:authorization-url",
        "https://id.example.com/authorize",
    );
    screen.edit("auth-x:token-url", "https://id.example.com/token");
    screen.edit("auth-x:client-id", "tinytoys-desktop");
    screen.draw("settings-collection-oauth");
    screen.act("save", 0);
    screen.act("set-close", 0);
    screen.act("tree-menu", row("Books").expect("a folder"));
    screen.pick(0);
    screen.setup.data(|d| d.set_menu_open(false));
    screen.act("auth-kind", 7);
    screen.edit("auth-x:access-key", "AKIDEXAMPLE");
    screen.edit("auth-x:region", "eu-west-1");
    screen.edit("auth-x:service", "s3");
    screen.draw("settings-folder-aws");
    screen.act("save", 0);
    screen.act("set-close", 0);

    screen.act("new-tab", 0);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 3);
    screen.act("auth-kind", 6);
    screen.edit("auth-x:user-name", "ada");
    screen.edit("auth-x:password", "not-a-real-password");
    let challenge = r#"Digest realm="r", nonce="abc", qop="auth-int""#;
    let headers = [("WWW-Authenticate", challenge)];
    screen.send(Answer::ok(401, &headers, "Unauthorized"));
    screen.act("pane", 1);
    screen.draw("auth-digest-unsupported");
}

#[test]
fn render_auth_settings_light_and_dark() {
    for dark in [false, true] {
        std::thread::spawn(move || settings_states(dark))
            .join()
            .expect("renders");
    }
}

#[test]
fn render_auth_states_light_and_dark() {
    for dark in [false, true] {
        std::thread::spawn(move || states(dark))
            .join()
            .expect("renders");
    }
}
