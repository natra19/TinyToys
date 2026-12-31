//! Cases from the review: calling off a popup paste, a restore that fails, a clipboard that
//! changes under the popup.

use std::cell::RefCell;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tt_core::convert::Format;
use tt_win::clipboard::Retention;

use super::super::convert::Converter;
use super::super::desktop::Chord;
use super::super::worker::Worker;
use super::super::{CopyKind, Engine, PasteSource, PopupGuard, messages};
use super::fake::{Clip, Fake, Fault, Happening, Step};
use super::{Rig, options};

const TARGET: Option<u8> = Some(1);

macro_rules! golden {
    ($input:literal, $output:literal) => {
        (
            include_str!(concat!("../../../../../tt-core/tests/golden/", $input)),
            include_str!(concat!("../../../../../tt-core/tests/golden/", $output)),
        )
    };
}

fn rig(clip: Clip) -> Rig {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = clip;
    rig
}

/// A popup that is open and in front.
fn popup(clip: Clip) -> (Rig, PopupGuard) {
    let mut rig = rig(clip);
    rig.engine.open_popup(TARGET, &options());
    rig.engine.desktop.popup_front = true;
    rig.engine.desktop.foreground = false;
    rig.engine.desktop.steps.clear();
    let guard = PopupGuard {
        window: Some(7),
        ..PopupGuard::default()
    };
    (rig, guard)
}

fn choose(rig: &mut Rig, guard: &PopupGuard) {
    let choice = PasteSource::Current(Format::PlainText);
    rig.engine
        .paste_from_popup(choice, guard.clone(), &options());
}

fn untouched(rig: &Rig) {
    let desktop = &rig.engine.desktop;
    assert_eq!(desktop.sequence, 10, "written");
    assert_eq!(desktop.count(Step::Send(Chord::Paste)), 0);
    assert!(rig.notices().is_empty());
}

fn formatted() -> Clip {
    Clip {
        html: Some("<b>bold</b>".to_owned()),
        ..Clip::text("bold")
    }
}

fn secret() -> Clip {
    Clip {
        private: true,
        ..formatted()
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn a_popup_paste_takes_the_focus_back_and_pastes() {
    let (mut rig, guard) = popup(formatted());
    choose(&mut rig, &guard);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 1);
}

#[test]
fn esc_during_a_pending_paste_writes_and_sends_nothing() {
    let (mut rig, guard) = popup(formatted());
    guard.cancelled.store(true, Ordering::SeqCst);
    choose(&mut rig, &guard);
    untouched(&rig);
    assert_eq!(rig.engine.desktop.count(Step::Activate), 0);

    let (mut rig, guard) = popup(formatted());
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![
        (ms(100), Happening::Cancel(guard.cancelled.clone())),
        (ms(200), Happening::ReleaseKeys),
    ];
    choose(&mut rig, &guard);
    untouched(&rig);
}

#[test]
fn esc_during_the_settle_sends_nothing_and_restores() {
    let (mut rig, guard) = popup(formatted());
    rig.engine.desktop.later = vec![(ms(1), Happening::Cancel(guard.cancelled.clone()))];
    choose(&mut rig, &guard);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn a_window_the_user_moved_to_keeps_the_focus() {
    let (mut rig, guard) = popup(formatted());
    rig.engine.desktop.popup_front = false;
    choose(&mut rig, &guard);
    untouched(&rig);
    assert_eq!(rig.engine.desktop.count(Step::Activate), 0);

    // the user leaves while the hotkey's keys are still held
    let (mut rig, guard) = popup(formatted());
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![
        (ms(100), Happening::Switch),
        (ms(200), Happening::ReleaseKeys),
    ];
    choose(&mut rig, &guard);
    untouched(&rig);
}

#[test]
fn a_clipboard_that_changed_under_the_popup_is_not_pasted() {
    let (mut rig, guard) = popup(formatted());
    rig.engine.desktop.put(Clip::text("newer"));
    choose(&mut rig, &guard);
    assert_eq!(rig.notices(), [messages::CLIPBOARD_CHANGED]);
    assert_eq!(rig.engine.desktop.clip, Clip::text("newer"));
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
    let activations = rig.engine.desktop.count(Step::Activate);
    assert_eq!(activations, 0, "focus taken for a refused paste");
}

#[test]
fn a_restore_is_retried_until_the_clipboard_is_free() {
    let mut rig = rig(formatted());
    rig.engine.desktop.restore_fault = Some(Fault::Busy);
    rig.engine.desktop.later = vec![(ms(3000), Happening::RestoreWorksAgain)];
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
    assert_eq!(rig.engine.desktop.clip, formatted());
    assert!(rig.notices().is_empty());
    assert_eq!(rig.status().restore, None);
}

#[test]
fn a_private_result_is_cleared_and_the_original_kept_when_restoring_fails() {
    for elevated in [false, true] {
        let mut rig = rig(secret());
        rig.engine.desktop.elevated = elevated;
        rig.engine.desktop.restore_fault = Some(Fault::Busy);
        rig.engine
            .paste_direct(TARGET, Format::PlainText, &options());
        assert_eq!(rig.engine.desktop.clip.text, None, "result left behind");
        let notice = rig.notices().join("");
        assert!(notice.ends_with(messages::RESTORE_PENDING), "{notice}");
        assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));

        rig.engine.desktop.restore_fault = None;
        rig.engine.restore_previous();
        assert_eq!(rig.engine.desktop.clip, secret());
        assert_eq!(rig.status().restore, None);
    }
}

#[test]
fn a_failed_restore_keeps_the_offer_for_another_try() {
    let mut rig = rig(formatted());
    rig.engine.desktop.restore_fault = Some(Fault::Busy);
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
    rig.engine.restore_previous();
    assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));
    rig.engine.desktop.restore_fault = None;
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn another_run_keeps_the_original_of_an_earlier_failure() {
    let mut rig = rig(formatted());
    rig.engine.desktop.valid = false;
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
    rig.engine.desktop.valid = true;
    // a run that writes nothing, then one that writes our own leftover again
    rig.engine
        .paste_direct(TARGET, Format::Markdown, &options());
    assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));
    rig.engine.desktop.valid = false;
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn a_copy_that_cannot_be_put_back_offers_the_original() {
    let mut rig = rig(formatted());
    rig.engine.desktop.selection = Some((
        Clip {
            files: vec!["a.txt".into()],
            ..Clip::default()
        },
        ms(40),
    ));
    rig.engine.desktop.restore_fault = Some(Fault::Busy);
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    let expected = format!("{} {}", messages::NO_TEXT, messages::RESTORE_PENDING);
    assert_eq!(rig.notices(), [expected]);
    rig.engine.desktop.restore_fault = None;
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn an_original_restored_only_in_part_is_said() {
    let mut rig = rig(Clip {
        unfaithful: true,
        ..formatted()
    });
    rig.engine.desktop.selection = Some((
        Clip {
            files: vec!["a.txt".into()],
            ..Clip::default()
        },
        ms(40),
    ));
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    let expected = format!("{} {}", messages::NO_TEXT, messages::RESTORE_PARTIAL);
    assert_eq!(rig.notices(), [expected]);
}

#[test]
fn a_write_that_timed_out_but_happened_offers_the_original() {
    let mut rig = rig(formatted());
    rig.engine.desktop.write_fault = Some(Fault::Timeout);
    rig.engine.desktop.writes_despite_timeout = true;
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
    assert_eq!(rig.notices(), [messages::BUSY]);
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn a_target_that_lost_focus_before_the_copy_is_said() {
    let mut rig = rig(formatted());
    rig.engine.desktop.foreground = false;
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    assert_eq!(rig.notices(), [messages::COPY_WINDOW_CHANGED]);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Copy)), 0);
}

#[test]
fn a_source_that_writes_twice_is_read_after_the_second_write() {
    let mut rig = rig(formatted());
    rig.engine.desktop.selection = Some((Clip::default(), ms(40)));
    rig.engine.desktop.later = vec![(ms(60), Happening::ForeignCopy("full"))];
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    assert_eq!(rig.engine.desktop.clip.text.as_deref(), Some("full"));
    assert_eq!(rig.notices(), ["Collected 1 item"]);
}

#[test]
fn private_text_shows_no_length() {
    let mut rig = rig(secret());
    rig.engine.open_popup(TARGET, &options());
    let shown = format!("{:?}", rig.take_events().iter().find_map(super::source));
    assert_eq!(shown, r#"Some("Private text")"#);
}

#[test]
fn the_markdown_golden_files_paste_through_the_module() {
    let cases = [
        golden!("markdown/chrome.html", "markdown/chrome.html.md"),
        golden!("markdown/excel.html", "markdown/excel.html.md"),
        golden!("markdown/gdocs.html", "markdown/gdocs.html.md"),
        golden!("markdown/word.html", "markdown/word.html.md"),
    ];
    for (html, expected) in cases {
        let clip = Clip {
            raw_html: Some(html.replace("\r\n", "\n")),
            ..Clip::text("plain")
        };
        pasted(clip, Format::Markdown, expected);
    }
}

#[test]
fn the_json_golden_files_paste_through_the_module() {
    let cases = [
        golden!("json/comma.csv", "json/comma.csv.out"),
        golden!("json/lines.txt", "json/lines.txt.out"),
        golden!("json/order.xml", "json/order.xml.out"),
        golden!("json/semicolon.csv", "json/semicolon.csv.out"),
        golden!("json/sep.csv", "json/sep.csv.out"),
        golden!("json/tab.tsv", "json/tab.tsv.out"),
        golden!("json/valid.json", "json/valid.json.out"),
    ];
    for (text, expected) in cases {
        let text = text.replace("\r\n", "\n");
        pasted(Clip::text(&text), Format::Json, expected);
    }
}

/// Pastes with restore off, so that the result stays on the clipboard to be read.
fn pasted(clip: Clip, format: Format, expected: &str) {
    let mut rig = rig(clip);
    let mut options = options();
    options.restore = false;
    rig.engine.paste_direct(TARGET, format, &options);
    let desktop = &rig.engine.desktop;
    assert_eq!(desktop.count(Step::Write(Retention::Normal)), 1);
    let actual = desktop.clip.text.as_deref().unwrap_or_default();
    let expected = expected.replace("\r\n", "\n");
    let expected = expected.strip_suffix('\n').unwrap_or(&expected);
    assert_eq!(actual.replace("\r\n", "\n"), expected);
}

/// Everything this thread logs while `run` runs. The subscriber is the global one: with a
/// scoped one, a test on another thread can leave a call site switched off.
fn logged(run: impl FnOnce()) -> String {
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(|| Log)
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("only one test captures");
    run();
    LOG.with_borrow(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

thread_local! {
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

struct Log;

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend_from_slice(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_run_that_fails_to_restore_logs_no_content() {
    let log = logged(|| {
        let mut rig = rig(Clip {
            private: true,
            ..Clip::text("sesame-7f3a")
        });
        rig.engine.desktop.restore_fault = Some(Fault::Busy);
        rig.engine
            .paste_direct(TARGET, Format::PlainText, &options());
        rig.engine.restore_previous();
    });
    assert!(log.contains("restore failed"), "nothing captured: {log}");
    assert!(!log.contains("sesame"), "{log}");
}

#[test]
fn stopping_the_worker_releases_the_engine_and_what_it_holds() {
    let held = Arc::new(());
    let inside = held.clone();
    let folder = tempfile::tempdir().expect("temp dir");
    let path = folder.path().to_path_buf();
    let worker = Worker::start(Arc::default(), move || {
        Engine::new(Fake::default(), path, Converter::default(), move |_| {
            let _keeps = &inside;
        })
    })
    .expect("worker");
    worker.stop();
    assert_eq!(Arc::strong_count(&held), 1);
}
