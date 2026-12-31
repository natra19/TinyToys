use std::time::{Duration, Instant};

use tt_win::clipboard::{self, ClipboardError, Item, READ_TIMEOUT};
use tt_win::input::Modifiers;
use tt_win::test_support::{
    DelayedSource, DesktopSession, EditKind, TestWindow, WindowOptions, chord,
};

use crate::common::{C, clipboard_text, desktop, report, wait_until, write_hidden};

const SELECTED: &str = "TT-MARK alpha beta";

/// Presses Ctrl+C; returns how long the sequence number took to change.
fn copy(session: &DesktopSession, window: &TestWindow) -> Option<Duration> {
    assert!(window.focus(), "test window not in front");
    let before = clipboard::sequence_number();
    let start = Instant::now();
    chord(
        session,
        &window.target().expect("target"),
        Modifiers::CTRL,
        C,
    )
    .expect("send");
    wait_until(Duration::from_secs(1), || {
        clipboard::sequence_number() != before
    })
    .then(|| start.elapsed())
}

fn with_and_without_selection(
    session: &DesktopSession,
    label: &str,
    kind: EditKind,
    options: WindowOptions,
    rounds: usize,
) {
    let window = TestWindow::open(kind, options).expect("test window");
    window.set_text(SELECTED);
    let (mut slowest, mut misses, mut false_changes) = (Duration::ZERO, 0, 0);
    for _ in 0..rounds {
        write_hidden(vec![Item::Text("TT-MARK before".into())]);
        window.select_none();
        false_changes += usize::from(copy(session, &window).is_some());
        window.select_all();
        match copy(session, &window) {
            Some(took) => {
                let start = Instant::now();
                misses += usize::from(clipboard_text().as_deref() != Some(SELECTED));
                slowest = slowest.max(took + start.elapsed());
                // A native copy, which would enter the history, has no marker.
                let content = clipboard::read(READ_TIMEOUT).expect("read the copy");
                assert!(
                    content.privacy.is_own_write(),
                    "{label}: the control copied itself"
                );
            }
            None => misses += 1,
        }
    }
    report(&format!(
        "S4 {label}: {rounds} rounds, {misses} missed, {false_changes} false changes, slowest copy+read {} ms",
        slowest.as_millis()
    ));
    assert_eq!((misses, false_changes), (0, 0), "{label}");
}

#[test]
#[ignore = "uses the real desktop"]
fn s4_sequence_number() {
    let Some(desktop) = desktop() else { return };
    let session = &desktop.session;
    with_and_without_selection(
        session,
        "Edit",
        EditKind::Edit,
        WindowOptions::default(),
        20,
    );
    // The helper copies for both controls, so no copy reaches the history.
    with_and_without_selection(
        session,
        "RichEdit",
        EditKind::RichEdit,
        WindowOptions::default(),
        5,
    );
    let delayed = WindowOptions {
        delayed_copy: Some(Duration::from_millis(300)),
        ..WindowOptions::default()
    };
    with_and_without_selection(session, "Edit, delayed 300 ms", EditKind::Edit, delayed, 5);
}

#[test]
#[ignore = "uses the real clipboard"]
fn s4_source_that_never_renders_times_out() {
    let Some(_desktop) = desktop() else { return };
    let source = DelayedSource::start(None).expect("source");
    let start = Instant::now();
    // Busy when a clipboard listener asked for the data first and is stuck with it.
    let stuck = |r: &Result<_, ClipboardError>| {
        matches!(r, Err(ClipboardError::Timeout | ClipboardError::Busy))
    };
    let first = clipboard::read(Duration::from_millis(500));
    assert!(stuck(&first), "{first:?}");
    let waited = start.elapsed();
    let start = Instant::now();
    let second = clipboard::read(Duration::from_millis(500));
    assert!(stuck(&second), "{second:?}");
    report(&format!(
        "S4 hung source: {:?} after {} ms, next call {:?} after {} ms",
        first.err(),
        waited.as_millis(),
        second.err(),
        start.elapsed().as_millis()
    ));
    let start = Instant::now();
    drop(source);
    assert!(wait_until(Duration::from_secs(40), || clipboard::read(
        READ_TIMEOUT
    )
    .is_ok()));
    report(&format!(
        "S4 hung source killed: reads work again after {} ms",
        start.elapsed().as_millis()
    ));
}
