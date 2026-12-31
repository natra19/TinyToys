//! Bodies with files, GraphQL, cookies, captures, event streams and pictures, on the testing
//! backend with a scripted transport.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use slint::Model;

use super::desktop::Reply;
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

const MARK: &str = "zq9-secret-marker";

fn pick(setup: &Setup, path: PathBuf) {
    let token = *setup.desktop.picks.borrow().last().expect("a dialog");
    setup.reply(Reply::Picked {
        token,
        path: Some(path),
    });
}

fn file(folder: &tempfile::TempDir, name: &str, content: &[u8]) -> PathBuf {
    let path = folder.path().join(name);
    std::fs::write(&path, content).expect("a file");
    path
}

fn asked<T>(setup: &Setup, read: impl FnOnce(&[crate::jobs::fake::Asked]) -> T) -> T {
    read(&setup.desktop.script.asked.lock().expect("asked"))
}

fn header<'a>(asked: &'a crate::jobs::fake::Asked, name: &str) -> Option<&'a str> {
    asked
        .headers
        .iter()
        .find(|(found, _)| found.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn send_to(setup: &Setup, url: &str, answer: Answer) {
    setup.edit("url", url);
    setup.desktop.script.push(answer);
    setup.act("send", 0);
    setup.answer();
}

fn title(setup: &Setup) -> String {
    match setup.data(|d| d.get_dialog()) {
        5 => setup.data(|d| d.get_q_title()).into(),
        _ => String::new(),
    }
}

#[test]
fn a_multipart_body_sends_the_chosen_file_and_shows_it_by_name_and_size() {
    let setup = Setup::opened();
    let folder = tempfile::tempdir().expect("folder");
    setup.act("body-kind", 5);
    setup.edit("form:0:name", "note");
    setup.edit("form:0:value", "hello");
    setup.act("form:add-file", 0);
    setup.act("form:choose", 1);
    pick(&setup, file(&folder, "cover.bin", b"FILE-BYTES"));
    let row = setup.data(|d| d.get_form().row_data(1).expect("a row"));
    assert!(row.file);
    assert_eq!(row.note, "10 bytes");

    send_to(&setup, "http://a.test/u", Answer::ok(200, &[], "ok"));
    assert_eq!(title(&setup), "", "chosen on this PC: no question");
    asked(&setup, |all| {
        let kind = header(&all[0], "Content-Type").expect("typed");
        let boundary = kind.split_once("boundary=").expect("a boundary").1;
        let body = String::from_utf8(all[0].body.clone()).expect("text");
        assert!(body.starts_with(&format!("--{boundary}\r\n")), "{body}");
        assert!(body.contains("name=\"note\"\r\n\r\nhello\r\n"), "{body}");
        assert!(body.contains("filename=\"cover.bin\""), "{body}");
        assert!(body.contains("FILE-BYTES"), "{body}");
    });
    let sent = setup.window(|w| {
        let state = w.inner();
        let state = state.state.borrow();
        state.current().outcome().expect("done").sent.body.clone()
    });
    assert!(sent.contains("<cover.bin, 10 bytes>"), "{sent}");
    assert!(!sent.contains("FILE-BYTES"));
}

#[test]
fn a_typed_file_path_is_asked_about_before_any_byte_and_a_network_path_is_not_opened() {
    let setup = Setup::opened();
    let folder = tempfile::tempdir().expect("folder");
    let path = file(&folder, "private.txt", b"private");
    setup.act("body-kind", 5);
    setup.act("form:add-file", 0);
    setup.edit("form:0:value", &path.to_string_lossy());
    setup.edit("url", "http://a.test/u");
    setup.act("send", 0);
    assert_eq!(title(&setup), "Let this request read a file?");
    assert!(setup.desktop.requests.borrow().is_empty());
    setup.act("question", -1);
    assert!(setup.desktop.requests.borrow().is_empty());

    setup.edit("form:0:value", r"\\nowhere.invalid\share\x");
    assert_eq!(
        setup
            .data(|d| d.get_form().row_data(0).expect("a row"))
            .note,
        "network location: choose the file"
    );
    setup.act("send", 0);
    assert_eq!(title(&setup), "Choose the file yourself");
    assert!(setup.desktop.requests.borrow().is_empty());
}

#[test]
fn a_file_body_is_sent_from_disk_with_its_content_type() {
    let setup = Setup::opened();
    let folder = tempfile::tempdir().expect("folder");
    setup.act("body-kind", 6);
    setup.act("file-choose", 0);
    pick(&setup, file(&folder, "a.dat", b"0123"));
    setup.edit("file-type", "text/csv");
    assert_eq!(setup.data(|d| d.get_file_note()), "4 bytes, sent from disk");
    send_to(&setup, "http://a.test/u", Answer::ok(200, &[], "ok"));
    asked(&setup, |all| {
        assert_eq!(all[0].body, b"0123");
        assert_eq!(header(&all[0], "Content-Type"), Some("text/csv"));
    });
}

#[test]
fn graphql_posts_json_and_invalid_variables_block_the_send() {
    let setup = Setup::opened();
    setup.act("body-kind", 7);
    assert_eq!(setup.data(|d| d.get_method()), "POST");
    setup.edit("body", "query { a }");
    setup.edit("gql-vars", "{ broken");
    setup.edit("url", "http://a.test/g");
    setup.act("send", 0);
    assert!(setup.desktop.requests.borrow().is_empty());
    assert_eq!(
        setup.data(|d| d.get_message()),
        "The GraphQL variables are not valid JSON."
    );
    setup.edit("gql-vars", r#"{"n": 1}"#);
    send_to(&setup, "http://a.test/g", Answer::ok(200, &[], "ok"));
    asked(&setup, |all| {
        assert_eq!(
            all[0].body,
            br#"{"query":"query { a }","variables":{"n": 1}}"#
        );
        assert_eq!(header(&all[0], "Content-Type"), Some("application/json"));
    });
}

#[test]
fn cookies_are_stored_from_every_hop_sent_back_listed_deleted_and_kept_encrypted() {
    let setup = Setup::opened();
    setup.desktop.script.push(Answer::ok(
        302,
        &[("Location", "/next"), ("Set-Cookie", "first=1; Path=/")],
        "",
    ));
    send_to(
        &setup,
        "http://a.test/start",
        Answer::ok(
            200,
            &[("Set-Cookie", &format!("sid={MARK}; Path=/; Max-Age=600"))],
            "ok",
        ),
    );
    asked(&setup, |all| {
        assert_eq!(header(&all[0], "Cookie"), None);
        assert_eq!(header(&all[1], "Cookie"), Some("first=1"));
    });
    assert_eq!(setup.data(|d| d.get_cookies_label()), "Cookies 2");
    let stored = std::fs::read(setup.local().join("cookies.bin")).expect("written");
    assert!(!stored.windows(MARK.len()).any(|w| w == MARK.as_bytes()));

    send_to(&setup, "http://a.test/again", Answer::ok(200, &[], "ok"));
    asked(&setup, |all| {
        let cookie = header(&all[2], "Cookie").expect("sent back");
        assert!(cookie.contains(MARK) && cookie.contains("first=1"));
    });
    send_to(&setup, "http://other.test/", Answer::ok(200, &[], "ok"));
    asked(&setup, |all| assert_eq!(header(&all[3], "Cookie"), None));

    setup.act("res-tab", 2);
    assert_eq!(setup.data(|d| d.get_cookies().row_count()), 2);
    setup.act("cookie-delete", 0);
    assert_eq!(setup.data(|d| d.get_cookies().row_count()), 1);
    setup.act("cookies-clear", 0);
    assert_eq!(setup.data(|d| d.get_cookies().row_count()), 0);
}

fn capture_row(setup: &Setup, row: usize, path: &str, variable: &str) {
    setup.act("capture-add", 0);
    setup.edit(&format!("capture:{row}:path"), path);
    setup.edit(&format!("capture:{row}:variable"), variable);
}

const LOGIN: &str = r#"{"token":"zq9-secret-marker","id":7}"#;

#[test]
fn a_captured_secret_fills_the_next_request_and_asks_for_another_host() {
    let setup = Setup::opened();
    capture_row(&setup, 0, "$.token", "token");
    setup.act("capture-secret", 0);
    capture_row(&setup, 1, "$.nothing", "other");
    send_to(
        &setup,
        "http://a.test/login",
        Answer::ok(200, &[("Content-Type", "application/json")], LOGIN),
    );
    assert_eq!(
        setup.data(|d| d.get_res_notes()),
        "Couldn't update other. $.nothing was missing. No value was captured."
    );
    // the same server: no question
    setup.act("capture-remove", 0);
    setup.act("capture-remove", 0);
    setup.edit("headers:0:name", "X-T");
    setup.edit("headers:0:value", "{{token}}");
    send_to(&setup, "http://a.test/me", Answer::ok(200, &[], "ok"));
    assert_eq!(title(&setup), "");
    asked(&setup, |all| assert_eq!(header(&all[1], "X-T"), Some(MARK)));

    setup.edit("url", "http://evil.test/me");
    setup.act("send", 0);
    assert_eq!(title(&setup), "Send a captured value to a new host?");
    assert!(setup.desktop.requests.borrow().is_empty());
    setup.act("question", -1);
    // `Until closed`: in no file at all
    setup.window(|w| w.inner().save_local());
    setup.settle();
    for entry in std::fs::read_dir(setup.local()).expect("folder").flatten() {
        let bytes = std::fs::read(entry.path()).unwrap_or_default();
        let found = bytes.windows(MARK.len()).any(|w| w == MARK.as_bytes());
        assert!(!found, "{:?}", entry.file_name());
    }
}

#[test]
fn a_capture_kept_on_this_pc_is_encrypted_and_comes_from_every_source() {
    let setup = Setup::opened();
    for (row, source, path) in [(0, 0, ""), (1, 1, "X-Id"), (2, 2, "sid"), (3, 3, "$.id")] {
        setup.act("capture-add", 0);
        setup.act("capture-source", row * 4 + source);
        if !path.is_empty() {
            setup.edit(&format!("capture:{row}:path"), path);
        }
        setup.edit(&format!("capture:{row}:variable"), &format!("v{row}"));
        setup.act("capture-keep", row * 4 + 1);
    }
    let headers = [
        ("Content-Type", "application/json"),
        ("X-Id", "abc"),
        ("Set-Cookie", "sid=zz; Path=/"),
    ];
    send_to(
        &setup,
        "http://a.test/login",
        Answer::ok(201, &headers, LOGIN),
    );
    assert_eq!(setup.data(|d| d.get_res_notes()), "");
    for _ in 0..4 {
        setup.act("capture-remove", 0);
    }
    send_to(
        &setup,
        "http://a.test/{{v0}}/{{v1}}/{{v2}}/{{v3}}",
        Answer::ok(200, &[], "ok"),
    );
    assert_eq!(title(&setup), "");
    asked(&setup, |all| {
        assert_eq!(all[1].url, "http://a.test:80/201/abc/zz/7");
    });
    assert!(setup.local().join("secrets.bin").exists());
}

#[test]
fn an_event_stream_is_shown_while_it_arrives_and_stop_keeps_it() {
    let setup = Setup::opened();
    let events = [("Content-Type", "text/event-stream")];
    let mut answer = Answer::ok(200, &events, "data: one\n\ndata: two\n\n");
    answer.stays_open = true;
    setup.edit("url", "http://a.test/events");
    setup.desktop.script.push(answer);
    setup.act("send", 0);
    let job = setup
        .desktop
        .requests
        .borrow_mut()
        .pop_front()
        .expect("job");
    let thread = std::thread::spawn(job);
    let started = Instant::now();
    while setup.data(|d| d.get_res_state()) != 5 {
        assert!(started.elapsed() < Duration::from_secs(10), "no live view");
        std::thread::sleep(Duration::from_millis(5));
        setup.window(|w| w.inner().sync());
        setup.settle();
    }
    // the events arrive one read after the headers
    while !setup.data(|d| d.get_res_sentence()).ends_with("2 events") {
        assert!(started.elapsed() < Duration::from_secs(10), "no events");
        std::thread::sleep(Duration::from_millis(5));
        setup.window(|w| w.inner().sync());
        setup.settle();
    }
    assert!(setup.find("http-stop").is_some());
    setup.act("stop-stream", 0);
    thread.join().expect("the request ends");
    setup.settle();
    assert_eq!(setup.data(|d| d.get_res_state()), 2);
    assert_eq!(
        setup.data(|d| d.get_res_notes()),
        "Stopped. 2 events arrived."
    );
    assert_eq!(setup.data(|d| d.get_res_size()), "22 bytes");
}

#[test]
fn closing_the_window_ends_a_stream() {
    let mut setup = Setup::opened();
    let mut answer = Answer::ok(200, &[("Content-Type", "text/event-stream")], "data: 1\n\n");
    answer.stays_open = true;
    setup.edit("url", "http://a.test/events");
    setup.desktop.script.push(answer);
    setup.act("send", 0);
    let job = setup
        .desktop
        .requests
        .borrow_mut()
        .pop_front()
        .expect("job");
    let thread = std::thread::spawn(job);
    std::thread::sleep(Duration::from_millis(20));
    tt_core::Module::stop(&mut setup.module);
    let started = Instant::now();
    while !thread.is_finished() {
        assert!(started.elapsed() < Duration::from_secs(10), "left running");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn png_image(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    let pixels = vec![90; (width * height * 3) as usize];
    writer.write_image_data(&pixels).expect("pixels");
    writer.finish().expect("end");
    bytes
}

#[test]
fn an_image_response_opens_as_a_preview() {
    let setup = Setup::opened();
    send_to(
        &setup,
        "http://a.test/p.png",
        Answer::ok(200, &[("Content-Type", "image/png")], png_image(40, 30)),
    );
    assert!(setup.data(|d| d.get_preview_available()));
    assert_eq!(setup.data(|d| d.get_view_mode()), 2);
    assert_eq!(setup.data(|d| d.get_picture_width()), 40);
    assert_eq!(setup.data(|d| d.get_picture_height()), 30);
    assert_eq!(setup.data(|d| d.get_picture_kind()), "PNG");
    send_to(&setup, "http://a.test/t", Answer::ok(200, &[], "text"));
    assert!(!setup.data(|d| d.get_preview_available()));
    assert_eq!(setup.data(|d| d.get_view_mode()), 0);
}

#[test]
fn use_this_value_sets_the_variable_and_can_keep_it_updated() {
    let setup = Setup::opened();
    let json = [("Content-Type", "application/json")];
    let body = r#"{"items":[{"id":"b-204"}]}"#;
    send_to(&setup, "http://a.test/list", Answer::ok(200, &json, body));
    // pretty: line 3 holds `"id": "b-204"`
    setup.window(|w| {
        w.inner().viewer.reveal(crate::viewer::Side::Left, 3, 0);
    });
    setup.act("use-value", 0);
    let lead = setup.data(|d| d.get_f_lead());
    assert!(lead.starts_with("From $.items[0].id\nSent "), "{lead}");
    assert_eq!(setup.data(|d| d.get_f_value()), "id");
    setup.act("form-check", 0);
    setup.act("form-ok", 0);
    assert_eq!(setup.data(|d| d.get_dialog()), 0);
    assert_eq!(setup.data(|d| d.get_captures().row_count()), 1);
    send_to(
        &setup,
        "http://a.test/items/{{id}}",
        Answer::ok(200, &[], "ok"),
    );
    asked(&setup, |all| {
        assert_eq!(all[1].url, "http://a.test:80/items/b-204")
    });
}
