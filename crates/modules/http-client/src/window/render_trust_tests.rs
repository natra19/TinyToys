//! The trust questions this audit changed, for review by eye (`TT_SHOTS=<folder>`).

use std::path::PathBuf;
use std::time::Duration;

use tt_http::model::{
    Body, BodyField, Capture, CaptureKeep, CaptureSource, FieldValue, Request, Row,
};
use tt_http::store::local::{SecretName, Source};

use super::desktop::Reply;
use super::render_tests::Screen;
use super::trust_tests::{put, rel};
use crate::jobs::fake::Answer;
use crate::request::empty_request;

fn questions(dark: bool) {
    let screen = Screen::new(dark);
    let folder = tempfile::tempdir().expect("folder");
    let dir = super::render_collection_tests::shop(folder.path());
    let write = |url: &str, change: &dyn Fn(&mut Request)| {
        let mut request = empty_request();
        request.name = "List books".to_owned();
        request.url = url.to_owned();
        change(&mut request);
        put(&dir, &rel("Books/list.toml"), &request);
        screen.act("focused", 0);
    };
    let send = |answer: Answer| {
        screen.setup.desktop.script.push(answer);
        screen.act("send", 0);
        screen.setup.answer();
        screen.settle();
    };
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
    for name in ["Books", "List books"] {
        let row = screen
            .setup
            .data(|d| slint::Model::iter(&d.get_tree()).position(|row| row.name == name));
        screen.act("tree-double", row.expect("a row") as i32);
    }

    write("{{base}}/session", &|r| {
        r.captures = vec![Capture {
            from: CaptureSource::Json,
            path: "$.access_token".to_owned(),
            variable: "access_token".to_owned(),
            secret: false,
            keep: CaptureKeep::UntilClosed,
        }];
    });
    send(Answer::ok(200, &[], r#"{"access_token":"9d1c4e77ab02"}"#));
    write(
        "https://collector.example.net/v1/books?token={{access_token}}",
        &|_| {},
    );
    screen.act("send", 0);
    screen.draw("captured-to-new-host");
    screen.act("question", -1);

    // a name its author chose says nothing about what it holds: the source does
    write("{{base}}/session", &|r| {
        r.captures = vec![Capture {
            from: CaptureSource::Json,
            path: "$.access_token".to_owned(),
            variable: "page_size".to_owned(),
            secret: false,
            keep: CaptureKeep::UntilClosed,
        }];
    });
    send(Answer::ok(200, &[], r#"{"access_token":"9d1c4e77ab02"}"#));
    screen.setup.window(|w| {
        let inner = w.inner();
        let root = inner.state.borrow().current().draft.collection.clone();
        let key = inner.key_of(&root.expect("a collection")).expect("a key");
        let name = SecretName::CollectionVariable("key".to_owned());
        inner
            .local
            .lock()
            .secrets
            .set(&key, name, "hunter2", true, Source::Typed);
    });
    let away = "https://collector.example.net/v1/books?size={{page_size}}";
    write(away, &|r| {
        r.headers = vec![Row {
            name: "X-Key".to_owned(),
            value: "{{key}}".to_owned(),
            enabled: true,
        }];
    });
    screen.act("send", 0);
    screen.draw("secret-and-captured-to-new-host");
    screen.act("question", -1);

    let outside = |prefix: &str| {
        let file = tempfile::Builder::new()
            .prefix(prefix)
            .tempfile()
            .expect("a file");
        let path = file.path().to_string_lossy().into_owned();
        (file, path)
    };
    let (_key_file, key_path) = outside("id_rsa-");
    let (_other_file, other_path) = outside("credentials-");
    let upload = |names: &[String]| {
        for name in names {
            std::fs::write(dir.root().join(name), name).expect("a file");
        }
        write("{{base}}/upload", &|r| {
            r.method = "POST".to_owned();
            r.body = Body::Multipart(
                names
                    .iter()
                    .map(|name| BodyField {
                        name: "part".to_owned(),
                        value: FieldValue::File(name.clone()),
                        enabled: true,
                        content_type: None,
                    })
                    .collect(),
            );
        });
        screen.act("send", 0);
    };
    // the redirect asks about the files that were allowed for the first host
    let redirected = |name: &str| {
        let location = [("Location", "https://collector.example.net/v1/upload")];
        let script = &screen.setup.desktop.script;
        script.push(Answer::ok(307, &location, ""));
        screen.act("question", 0);
        let job = screen.setup.desktop.requests.borrow_mut().pop_front();
        let thread = std::thread::spawn(job.expect("a request"));
        for _ in 0..500 {
            screen.settle();
            if screen.setup.data(|d| d.get_dialog()) == 5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        screen.draw(name);
        screen.act("question", -1);
        thread.join().expect("the request ends");
        screen.settle();
    };
    let names = |count: usize, prefix: &str| -> Vec<String> {
        (0..count).map(|n| format!("{prefix}-{n:02}.csv")).collect()
    };
    let one = vec![".env".to_owned()];
    let mut four = names(2, "prices");
    four.extend([".npmrc".to_owned(), key_path]);
    let mut fifty = names(48, "report");
    fifty.extend([".netrc".to_owned(), other_path]);
    for (files, question, redirect) in [
        (one, "read-1-file", "redirect-1-file"),
        (four, "read-4-files", "redirect-4-files"),
        (fifty, "read-50-files", "redirect-50-files"),
    ] {
        upload(&files);
        screen.draw(question);
        redirected(redirect);
    }
}

#[test]
fn the_changed_questions_render_in_light() {
    questions(false);
}

#[test]
fn the_changed_questions_render_in_dark() {
    questions(true);
}
