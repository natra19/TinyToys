//! The security audit of 2026-12-29: what runs off the UI thread, limits, outside text.

use slint::{ComponentHandle, Model};

use super::audit_tests::row;
use super::desktop::Reply;
use super::trust_tests::Shop;
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;

#[test]
fn a_dead_old_folder_is_looked_for_off_the_ui_thread() {
    let shop = Shop::new();
    let elsewhere = tempfile::tempdir().expect("folder");
    let copy = elsewhere.path().join("Shop");
    std::fs::create_dir(&copy).expect("folder");
    for file in ["collection.toml", "get.toml"] {
        std::fs::copy(shop.dir.root().join(file), copy.join(file)).expect("copied");
    }
    std::fs::remove_dir_all(shop.dir.root()).expect("moved away");
    shop.setup.act("open-collection", 0);
    let token = *shop.setup.desktop.picks.borrow().last().expect("a dialog");
    let replies = shop.setup.desktop.replies.clone();
    replies.lock().expect("replies").push(Reply::Picked {
        token,
        path: Some(copy),
    });
    shop.setup.deliver();
    shop.setup.desktop.run_jobs();
    // the collection is read, then shown; the question waits for the file system
    shop.setup.desktop.run_jobs();
    shop.setup.deliver();
    assert_eq!(shop.title(), "");
    shop.setup.settle();
    assert_eq!(shop.title(), "Is this the collection that was moved?");
}

#[test]
fn outside_text_reaches_the_window_cleaned() {
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/x");
    let mut answer = Answer::ok(200, &[], "ok");
    answer.reason = Some("OK\u{202E}live".to_owned());
    setup.desktop.script.push(answer);
    setup.act("send", 0);
    setup.answer();
    let title = setup.data(|d| d.get_res_title()).to_string();
    assert_eq!(title, "200 OKlive");
    setup.window(|w| {
        let inner = w.inner();
        inner.change(|draft| draft.request.name = "in\u{202E}voice".to_owned());
        inner.state.borrow_mut().tab().say("no\u{202E}pe", true);
        inner.sync();
    });
    setup.settle();
    let tab = setup.data(|d| d.get_tabs().row_data(0)).expect("a tab");
    assert_eq!(tab.title, "invoice");
    assert_eq!(setup.data(|d| d.get_message()), "nope");

    // a missing variable's name: no direction character makes it into one, and it is cut
    let name = "a".repeat(90);
    setup.edit("url", &format!("http://a.test/{{{{{name}}}}}"));
    setup.act("send", 0);
    let row = setup.data(|d| d.get_q_rows().row_data(0)).expect("a row");
    assert!(row.value.len() < 80, "{}", row.value);
    setup.act("question", -1);
    // the subject of a certificate
    *setup.desktop.certificates.borrow_mut() = vec![tt_win::cert_store::ClientCertificate {
        thumbprint: "bb".to_owned(),
        subject: "Ada\u{202E}live".to_owned(),
        issuer: "Test CA".to_owned(),
        not_after: std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_secs(2_000_000_000),
        has_private_key: true,
    }];
    setup.edit("url", "https://mtls.test/x");
    setup.act("auth-kind", 8);
    setup.act("choose-certificate", 0);
    let choice = setup.data(|d| d.get_f_choices().row_data(0)).expect("one");
    assert!(
        choice.starts_with("Ada") && !choice.contains('\u{202E}'),
        "{choice}"
    );
    setup.act("dialog-cancel", 0);
    // what a pasted command says was left out
    setup.window(|w| {
        w.inner()
            .import_command("curl http://a.test/y --re\u{202E}try 3");
    });
    setup.settle();
    let note = setup.data(|d| d.get_message()).to_string();
    assert!(
        note.contains("--re") && !note.contains('\u{202E}'),
        "{note}"
    );
}

#[test]
fn unsaved_settings_are_not_written_over_what_is_under_their_name() {
    let mut shop = Shop::new();
    let at = shop.row("Shop").expect("a row");
    shop.setup
        .act("tree-menu", i32::try_from(at).expect("small"));
    shop.setup.act("menu-pick", 5);
    shop.setup.edit("set:0:value", "http://mine.test");
    let precious = shop.dir.root().join("precious.txt");
    std::fs::write(&precious, "keep me").expect("a file");
    // a second name of the same file, as a link in a collection would be
    let planted = shop.dir.root().join("collection.toml.unsaved");
    std::fs::hard_link(&precious, &planted).expect("a link");
    // changed outside: the settings can't be written when the tool stops
    shop.collection(|c| c.variables.clear());
    shop.setup.window(|w| w.inner().save_settings_on_close());
    shop.setup.settle();
    assert_eq!(std::fs::read(&precious).expect("read"), b"keep me");
    let beside = shop.dir.root().join("collection.toml.2.unsaved");
    let kept = std::fs::read_to_string(beside).expect("written beside");
    assert!(kept.contains("http://mine.test"), "{kept}");
}

#[test]
fn use_this_value_reads_the_response_off_the_ui_thread() {
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/list");
    let json = [("Content-Type", "application/json")];
    let answer = Answer::ok(200, &json, r#"{"id":"b-204"}"#);
    setup.desktop.script.push(answer);
    setup.act("send", 0);
    setup.answer();
    setup.window(|w| {
        w.inner().viewer.reveal(crate::viewer::Side::Left, 1, 0);
    });
    setup.data(|d| d.invoke_act("use-value".into(), 0));
    assert_eq!(setup.data(|d| d.get_dialog()), 0, "not yet read");
    setup.settle();
    let lead = setup.data(|d| d.get_f_lead());
    assert!(lead.starts_with("From $.id\nSent "), "{lead}");
    setup.data(|d| d.invoke_act("form-ok".into(), 0));
    let set = |setup: &Setup| {
        setup.window(|w| {
            let inner = w.inner();
            let kept = inner.local.lock();
            let key = tt_http::store::trust::CollectionKey::globals();
            kept.session.names(&key).len()
        })
    };
    assert_eq!(set(&setup), 0, "not yet parsed");
    setup.settle();
    assert_eq!(set(&setup), 1);
}

/// A URL above the limit of TinyToys.
fn long_url() -> String {
    format!("http://a.test/?{}", "a".repeat(70_000))
}

#[test]
fn a_stored_tab_above_the_limits_is_left_and_the_others_are_restored() {
    let draft = |url: &str| {
        let mut draft = crate::request::Draft::default();
        url.clone_into(&mut draft.request.url);
        draft
    };
    let big = draft(&long_url());
    let good = draft("http://a.test/one");
    let shown = draft("http://a.test/two");
    let tabs = crate::request::store_tabs([&big, &good, &shown].into_iter(), 2);
    let (back, active, refused) = crate::request::restore_tabs(tabs);
    assert_eq!(back.len(), 2);
    assert_eq!(back[active].request.url, "http://a.test/two");
    assert_eq!(refused.len(), 1);
}

#[test]
fn a_typed_url_above_the_limit_is_not_assembled_for_show_nor_reopened() {
    let setup = Setup::opened();
    setup.edit("url", &long_url());
    let said = setup.data(|d| d.get_message()).to_string();
    assert_eq!(
        said,
        "Too large to show: the URL is over the limit of TinyToys."
    );
    assert_eq!(
        setup.data(|d| d.get_params().row_count()),
        1,
        "the empty row"
    );
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    setup.act("send", 0);
    setup.answer();
    setup.edit("url", "");
    setup.act("history", 0);
    setup.act("history-open", 0);
    assert_eq!(setup.data(|d| d.get_url()), "");
}

#[test]
fn a_pasted_command_above_the_limits_is_refused() {
    let command = format!("curl {}", long_url());
    let refused = crate::request::curl::import(&command, &Default::default());
    assert_eq!(
        refused.err().as_deref(),
        Some("Not imported: the URL is over the limit of TinyToys.")
    );
}

#[test]
fn a_command_with_a_credential_header_stays_out_of_clipboard_history() {
    // secrets are left off: the value may still be a real one, from a plain variable
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/x");
    setup.edit("headers:0:name", "X-Goog-Api-Key");
    setup.edit("headers:0:value", "zq9-typed");
    setup.act("copy-curl", 0);
    setup.act("dialog-confirm", 0);
    let copies = setup.desktop.copies.borrow();
    let (text, private) = copies.last().expect("copied");
    assert!(text.to_lowercase().contains("x-goog-api-key"), "{text}");
    assert!(*private);
}

#[test]
fn an_export_preview_runs_aside_stops_with_its_dialog_and_says_when_too_large() {
    let mut shop = Shop::new();
    let root = shop.dir.root().to_owned();
    let open = |shop: &Shop| {
        shop.setup.window(|w| w.inner().open_export(&root));
    };
    open(&shop);
    assert_eq!(shop.setup.desktop.previews.borrow().len(), 1);
    assert!(shop.setup.desktop.jobs.borrow().is_empty());
    let flag = shop.setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        match &state.dialog {
            super::state::Dialog::Export(form) => form.working.0.clone(),
            _ => panic!("no dialog"),
        }
    });
    shop.setup.act("exp-cancel", 0);
    assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
    // a header of one megabyte goes into each of seventy requests
    shop.collection(|c| c.headers = vec![row("X-Big", &"v".repeat(1024 * 1024))]);
    for number in 0..70 {
        shop.write_request(&format!("r{number}.toml"), "{{base}}/x");
    }
    shop.refocus();
    open(&shop);
    shop.setup.settle();
    let ui = shop.setup.ui();
    let transfer = ui.global::<crate::ui::TransferData<'_>>();
    let said = transfer.get_error().to_string();
    assert_eq!(
        said,
        "Couldn't export: the export would be larger than 64 MB."
    );
    assert!(!transfer.get_ready());
}
