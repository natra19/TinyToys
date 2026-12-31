//! Pictures of the bodies, captures, cookies, streams and previews (see `render_tests`).

use super::desktop::Reply;
use super::render_tests::Screen;
use crate::jobs::fake::Answer;
use crate::ui::{ViewerEvent, ViewerEventKind};

fn states(dark: bool) {
    let screen = Screen::new(dark);
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("cover.png");
    std::fs::write(&file, vec![7; 48_213]).expect("a file");

    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 2);
    screen.act("body-kind", 5);
    screen.edit("form:0:name", "title");
    screen.edit("form:0:value", "Lantern");
    screen.act("form:add-file", 0);
    screen.act("form:choose", 1);
    let token = *screen
        .setup
        .desktop
        .picks
        .borrow()
        .last()
        .expect("a dialog");
    screen.setup.reply(Reply::Picked {
        token,
        path: Some(file.clone()),
    });
    screen.act("form:add-file", 0);
    screen.edit("form:2:value", "C:/nowhere/missing.pdf");
    screen.draw("body-multipart");
    screen.act("body-kind", 6);
    screen.act("file-choose", 0);
    let token = *screen
        .setup
        .desktop
        .picks
        .borrow()
        .last()
        .expect("a dialog");
    screen.setup.reply(Reply::Picked {
        token,
        path: Some(file),
    });
    screen.draw("body-file");
    let long = "C:/Projects/bookshop/fixtures/uploads/2026/quarterly-reports/catalogue-final.pdf";
    screen.edit("file-path", long);
    screen.act("focus-url", 0);
    screen.draw("body-file-long");
    screen.act("body-kind", 5);
    screen.edit("form:0:value", long);
    screen.edit("form:2:value", long);
    screen.act("focus-url", 0);
    screen.draw("body-multipart-long");
    screen.act("body-kind", 7);
    screen.edit(
        "body",
        "query Books($first: Int) {\n  books(first: $first) {\n    title\n  }\n}",
    );
    screen.edit("gql-vars", "{\n  \"first\": 20\n}");
    screen.draw("body-graphql");

    screen.act("section", 4);
    screen.draw("captures-empty");
    for (row, source, path, name) in [
        (0, 3, "$.items[0].id", "bookId"),
        (1, 1, "X-Request-Id", "requestId"),
        (2, 0, "", "lastStatus"),
    ] {
        screen.act("capture-add", 0);
        screen.act("capture-source", row * 4 + source);
        if !path.is_empty() {
            screen.edit(&format!("capture:{row}:path"), path);
        }
        screen.edit(&format!("capture:{row}:variable"), name);
    }
    screen.act("capture-keep", 1);
    screen.act("capture-secret", 1);
    screen.draw("captures");

    screen.act("body-kind", 0);
    screen.send(Answer::ok(
        200,
        &[
            ("Content-Type", "application/json"),
            ("Set-Cookie", "session=4f9a1c77b2; Path=/; Secure; HttpOnly"),
            ("Set-Cookie", "theme=dark; Path=/v1; Max-Age=2592000"),
        ],
        r#"{"items":[{"id":"b-204"}]}"#,
    ));
    screen.act("pane", 1);
    screen.draw("captures-missed");
    screen.act("res-tab", 2);
    screen.draw("cookies");
    screen.act("res-tab", 0);

    let mut picture = Vec::new();
    let mut encoder = png::Encoder::new(&mut picture, 1200, 667);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    let pixels: Vec<u8> = (0..667)
        .flat_map(|y| (0..1200).flat_map(move |x| [(x / 5) as u8, (y / 3) as u8, 160]))
        .collect();
    writer.write_image_data(&pixels).expect("pixels");
    writer.finish().expect("end");
    screen.send(Answer::ok(200, &[("Content-Type", "image/png")], picture));
    screen.draw("preview");

    let events: String = (1..=40)
        .map(|n| format!("event: price\ndata: {{\"id\":{n},\"price\":12.5}}\n\n"))
        .collect();
    let mut answer = Answer::ok(200, &[("Content-Type", "text/event-stream")], events);
    answer.stays_open = true;
    screen.setup.desktop.script.push(answer);
    screen.act("send", 0);
    let job = screen.setup.desktop.requests.borrow_mut().pop_front();
    let thread = std::thread::spawn(job.expect("a job"));
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        screen.setup.window(|w| w.inner().sync());
        screen.settle();
        let sentence = screen.setup.data(|d| d.get_res_sentence());
        if sentence.ends_with("40 events") {
            break;
        }
    }
    // the next tick after the pause between two redraws follows the end
    std::thread::sleep(std::time::Duration::from_millis(300));
    screen.setup.window(|w| w.inner().sync());
    screen.settle();
    screen.draw("streaming");
    screen.setup.data(|d| {
        d.invoke_viewer_event(ViewerEvent {
            kind: ViewerEventKind::Scrolled,
            y: 0.0,
            ..ViewerEvent::default()
        })
    });
    screen.setup.window(|w| w.inner().sync());
    screen.settle();
    screen.draw("streaming-behind");
    screen.act("stop-stream", 0);
    thread.join().expect("ends");
    screen.settle();
    screen.draw("stream-stopped");
    several_files_to_a_new_host(&screen);
}

/// The question before a redirect takes the body's files to another host.
fn several_files_to_a_new_host(screen: &Screen) {
    let folder = tempfile::tempdir().expect("folder");
    screen.act("new-tab", 0);
    screen.edit("url", "https://api.example.com/v1/upload");
    screen.act("method", 1);
    screen.act("section", 2);
    screen.act("body-kind", 5);
    let names = [
        "catalogue.pdf",
        "cover.png",
        "prices.csv",
        "notes.txt",
        "a.bin",
    ];
    for (row, name) in (0..).zip(names) {
        let path = folder.path().join(name);
        std::fs::write(&path, name).expect("a file");
        screen.act("form:add-file", 0);
        screen.act("form:choose", row);
        let token = *screen
            .setup
            .desktop
            .picks
            .borrow()
            .last()
            .expect("a dialog");
        screen.setup.reply(Reply::Picked {
            token,
            path: Some(path),
        });
    }
    let away = [("Location", "https://files.example.net/upload")];
    screen.setup.desktop.script.push(Answer::ok(307, &away, ""));
    screen.act("send", 0);
    let job = screen.setup.desktop.requests.borrow_mut().pop_front();
    let thread = std::thread::spawn(job.expect("a job"));
    for _ in 0..500 {
        screen.settle();
        if screen.setup.data(|d| d.get_dialog()) == 5 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(screen.setup.data(|d| d.get_dialog()), 5, "no question");
    screen.draw("redirect-files");
    screen.act("question", -1);
    thread.join().expect("ends");
}

#[test]
fn bodies_and_more_render_in_light() {
    states(false);
}

#[test]
fn bodies_and_more_render_in_dark() {
    states(true);
}
