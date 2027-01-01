//! The window on the testing backend with a fake desktop and a scripted transport. Nothing
//! touches the network, the clipboard, dialogs or focus.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};
use tt_http::store::local::LocalStore;
use tt_win::http::HttpErrorKind;

use super::desktop::{Clip, Reply, TimerKind};
use super::fake::Kept;
use crate::adapters::Dpapi;
use crate::jobs::fake::Answer;
use crate::module::OPEN;
use crate::module::tests::Setup;
use tt_core::{Module, ModuleId};

const JSON: &[(&str, &str)] = &[("Content-Type", "application/json")];

fn send(setup: &Setup, url: &str) {
    setup.edit("url", url);
    setup.act("send", 0);
}

fn paste(setup: &Setup, field: &str, clip: Clip) {
    setup.data(|d| d.invoke_paste_requested(field.into(), "".into(), 0, 0));
    let token = *setup.desktop.reads.borrow().last().expect("a read");
    setup.reply(Reply::Clipboard { token, clip });
}

fn history(setup: &Setup) -> usize {
    LocalStore::new(setup.local(), Dpapi)
        .load_history()
        .value
        .len()
}

#[test]
fn a_request_is_sent_shown_and_recorded() {
    let setup = Setup::opened();
    assert!(setup.data(|d| d.get_pristine()));
    setup
        .desktop
        .script
        .push(Answer::ok(200, JSON, br#"{"a":1}"#.as_slice()));
    send(&setup, "http://127.0.0.1:1/x");
    assert_eq!(setup.data(|d| d.get_res_state()), 1);
    assert!(setup.data(|d| d.get_sending()));
    assert!(setup.desktop.armed(TimerKind::Elapsed));
    assert!(setup.find("http-cancel").is_some());

    setup.answer();
    assert_eq!(setup.data(|d| d.get_res_state()), 2);
    assert!(setup.data(|d| d.get_res_title()).starts_with("200"));
    assert!(!setup.data(|d| d.get_sending()));
    assert!(setup.data(|d| d.get_view().content_serial) > 0, "shown");
    assert_eq!(history(&setup), 1);
    setup.desktop.fire(TimerKind::Elapsed);
    assert!(!setup.desktop.armed(TimerKind::Elapsed), "nothing ticks");
}

#[test]
fn cancel_stops_the_request_and_keeps_nothing() {
    let setup = Setup::opened();
    setup.desktop.script.push(Answer::ok(200, &[], "late"));
    send(&setup, "http://127.0.0.1:1/x");
    assert!(setup.act("escape", 0));
    assert_eq!(setup.data(|d| d.get_res_state()), 4);
    setup.answer();
    assert_eq!(setup.data(|d| d.get_res_state()), 4);
    assert_eq!(history(&setup), 0);
}

#[test]
fn an_error_is_told_with_its_actions() {
    let setup = Setup::opened();
    setup
        .desktop
        .script
        .push(Answer::failing(HttpErrorKind::CannotConnect));
    send(&setup, "http://127.0.0.1:1/x");
    setup.answer();
    assert_eq!(setup.data(|d| d.get_res_state()), 3);
    assert!(!setup.data(|d| d.get_res_title()).is_empty());
    assert!(setup.find("http-send-again").is_some());
    assert_eq!(history(&setup), 1);
}

#[test]
fn a_pasted_command_fills_the_tab_and_private_text_does_not() {
    let setup = Setup::opened();
    paste(&setup, "url", Clip::Private);
    assert_eq!(setup.data(|d| d.get_url()), "");
    paste(
        &setup,
        "url",
        Clip::Text("curl -k -X PUT https://a.example/b -H 'X-A: 1'".into()),
    );
    assert_eq!(setup.data(|d| d.get_url()), "https://a.example/b");
    assert_eq!(setup.data(|d| d.get_method()), "PUT");
    assert!(setup.data(|d| d.get_unchecked()));
    assert!(setup.data(|d| d.get_message()).contains("-k"));
    paste(&setup, "paste-curl", Clip::Text("not a command".into()));
    assert_eq!(
        setup.data(|d| d.get_message()),
        "This is not a cURL command."
    );
    assert_eq!(setup.data(|d| d.get_url()), "https://a.example/b");
}

#[test]
fn a_missing_value_asks_first() {
    let setup = Setup::opened();
    send(&setup, "http://127.0.0.1:1/{{id}}");
    assert_eq!(setup.data(|d| d.get_dialog()), 5);
    assert!(setup.desktop.requests.borrow().is_empty());
    setup.act("question", 0);
    assert_eq!(setup.desktop.requests.borrow().len(), 1);
}

#[test]
fn what_is_not_built_is_refused() {
    let setup = Setup::opened();
    setup.edit("url", "http://127.0.0.1:1/");
    setup.act("proxy", 2);
    setup.act("send", 0);
    assert_eq!(
        setup.data(|d| d.get_message()),
        "This is not a valid proxy address."
    );
    assert!(setup.desktop.requests.borrow().is_empty());
}

#[test]
fn tabs_are_stored_and_come_back() {
    let mut setup = Setup::opened();
    setup.edit("url", "http://one.example/");
    setup.act("new-tab", 0);
    setup.edit("url", "http://two.example/");
    setup.module.stop();
    setup.settle();
    let settings = setup.host.settings.borrow().clone();
    let stored = LocalStore::new(setup.local(), Dpapi).load_tabs().value;
    assert_eq!(stored.tabs.len(), 2);
    assert_eq!(stored.active, 1);
    assert_eq!(settings.http_client, Default::default(), "size unchanged");
}

#[test]
fn a_closed_tab_cancels_its_request() {
    let setup = Setup::opened();
    setup.desktop.script.push(Answer::ok(200, &[], "x"));
    send(&setup, "http://127.0.0.1:1/x");
    setup.act("close-tab", -1);
    // the tab was typed into and never saved: don't save
    setup.act("question", 1);
    setup.answer();
    assert_eq!(setup.data(|d| d.get_res_state()), 0);
    assert_eq!(history(&setup), 0);
}

#[test]
fn copied_secrets_stay_out_of_clipboard_history() {
    let setup = Setup::opened();
    setup.edit("url", "http://127.0.0.1:1/x");
    setup.act("auth-kind", 3);
    setup.edit("auth-secret", "s3cret-token");
    setup.act("copy-curl", 0);
    assert_eq!(setup.data(|d| d.get_dialog()), 3);
    assert!(!setup.data(|d| d.get_curl_preview()).contains("s3cret"));
    setup.act("curl-secrets", 0);
    assert!(!setup.data(|d| d.get_curl_preview()).contains("s3cret"));
    setup.act("dialog-confirm", 0);
    let copies = setup.desktop.copies.borrow();
    let (text, private) = copies.last().expect("copied");
    assert!(text.contains("s3cret-token"));
    assert!(*private);
}

#[test]
fn a_response_is_searched_and_saved() {
    let setup = Setup::opened();
    setup
        .desktop
        .script
        .push(Answer::ok(200, &[("Content-Type", "text/plain")], "ab ab"));
    send(&setup, "http://127.0.0.1:1/x");
    setup.answer();
    assert!(setup.act("find", 0));
    setup.edit("find", "ab");
    assert_eq!(setup.data(|d| d.get_find_count()), "1 of 2");
    setup.act("find-next", 0);
    assert_eq!(setup.data(|d| d.get_find_count()), "2 of 2");

    setup.act("save-response", 0);
    let (token, request) = {
        let saves = setup.desktop.saves.borrow();
        let (token, request) = saves.last().expect("asked");
        (*token, request.file_name.clone())
    };
    assert_eq!(request, "response.txt");
    let target = Some(Box::new(Kept(setup.desktop.saved.clone())) as _);
    setup.reply(Reply::Target { token, target });
    assert_eq!(*setup.desktop.saved.lock().expect("saved"), b"ab ab");
}

#[test]
fn history_opens_an_entry_again() {
    let mut setup = Setup::opened();
    setup.desktop.script.push(Answer::ok(204, &[], ""));
    send(&setup, "http://127.0.0.1:1/old");
    setup.answer();
    setup.act("new-tab", 0);
    setup.act("history", 0);
    assert!(setup.data(|d| d.get_history_open()));
    setup.act("history-open", 0);
    assert_eq!(setup.data(|d| d.get_url()), "http://127.0.0.1:1/old");
    assert!(!setup.data(|d| d.get_history_open()));
    setup.act("history", 0);
    setup.act("clear-history", 0);
    setup.act("dialog-confirm", 0);
    assert_eq!(history(&setup), 0);
    setup.module.on_action(OPEN);
    assert_eq!(setup.host.failures.get(), 0);
}

#[test]
fn the_settings_button_opens_the_tool_page_and_leaves_the_window_open() {
    let setup = Setup::opened();
    setup
        .find("http-app-settings")
        .expect("the button")
        .invoke_accessible_default_action();
    setup.settle();
    assert_eq!(setup.host.pages.borrow()[..], [ModuleId::HttpClient]);
    assert!(setup.is_open());
}

fn chord(setup: &Setup, keys: &[Key]) {
    let window = setup.ui();
    for key in keys {
        let text: SharedString = (*key).into();
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
    }
    for key in keys.iter().rev() {
        let text: SharedString = (*key).into();
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    setup.settle();
}

#[test]
fn the_keys_send_cancel_and_open_tabs() {
    let setup = Setup::opened();
    setup.edit("url", "http://127.0.0.1:1/x");
    chord(&setup, &[Key::Control, Key::Return]);
    assert_eq!(setup.desktop.requests.borrow().len(), 1);
    chord(&setup, &[Key::Escape]);
    assert_eq!(setup.data(|d| d.get_res_state()), 4);
    let tabs = setup.data(|d| d.get_tabs().row_count());
    setup.act("new-tab", 0);
    assert_eq!(setup.data(|d| d.get_tabs().row_count()), tabs + 1);
}

#[test]
fn turning_the_tool_off_cancels_what_runs() {
    let mut setup = Setup::opened();
    setup.desktop.script.push(Answer::ok(200, &[], "late"));
    send(&setup, "http://127.0.0.1:1/x");
    setup.module.stop();
    setup.answer();
    assert_eq!(history(&setup), 0);
    assert!(setup.desktop.log.borrow().iter().any(|l| l == "join"));
}
