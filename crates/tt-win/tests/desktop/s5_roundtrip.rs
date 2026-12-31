use std::path::PathBuf;
use std::time::{Duration, Instant};

use tt_win::clipboard::{
    self, ClipboardError, Item, READ_TIMEOUT, Restored, Retention, Snapshot, Unfaithful, cf_html,
    format, register_format,
};
use tt_win::test_support::{ClipboardHolder, DelayedSource};

use crate::common::{clipboard_text, desktop, report, write_hidden};

fn snapshot() -> Snapshot {
    clipboard::snapshot(Duration::from_secs(10)).expect("snapshot")
}

fn bytes_of(snapshot: &Snapshot, id: u32) -> Option<&[u8]> {
    snapshot
        .formats
        .iter()
        .find(|f| f.id == id)
        .map(|f| f.data.as_slice())
}

/// Snapshot, overwrite, restore, snapshot again and compare byte for byte.
fn round_trip(label: &str, items: Vec<Item>, expected: &[u32]) {
    write_hidden(items);
    let first = snapshot();
    assert!(first.is_faithful(), "{label}: {:?}", first.problems);
    for &id in expected {
        assert!(
            bytes_of(&first, id).is_some(),
            "{label}: format {id} missing"
        );
    }
    write_hidden(vec![Item::Text("TT-MARK in between".into())]);
    clipboard::restore(&first, None, READ_TIMEOUT).expect("restore");
    let second = snapshot();
    assert!(second.is_faithful(), "{label}");
    let ids = |s: &Snapshot| s.formats.iter().map(|f| f.id).collect::<Vec<_>>();
    assert_eq!(ids(&first), ids(&second), "{label}: formats differ");
    for format in &first.formats {
        assert!(
            bytes_of(&second, format.id) == Some(&format.data),
            "{label}: {} differs",
            format.id
        );
    }
    report(&format!("S5 {label}: faithful, formats {:?}", ids(&first)));
}

fn sample_png() -> Vec<u8> {
    let mut dib = 40u32.to_le_bytes().to_vec();
    for value in [3u32, 2, 1 | 32 << 16, 0, 24, 0, 0, 0, 0] {
        dib.extend_from_slice(&value.to_le_bytes());
    }
    dib.extend((0u8..24).map(|i| i * 10));
    tt_win::imaging::dib_to_png(&dib).expect("png")
}

#[test]
#[ignore = "uses the real clipboard"]
fn s5_round_trips() {
    let Some(_desktop) = desktop() else { return };
    let png = sample_png();
    let dib = tt_win::imaging::to_dib(&png).expect("dib");
    let html = register_format("HTML Format");
    let rtf = register_format("Rich Text Format");
    let png_format = register_format("PNG");
    let custom = register_format("TinyToys.Test.Custom");
    let text = || Item::Text("TT-MARK Xin chào 漢字".into());
    round_trip("text", vec![text()], &[format::UNICODE_TEXT]);
    round_trip(
        "HTML",
        vec![text(), Item::Html(cf_html("<b>TT-MARK</b>"))],
        &[html],
    );
    round_trip(
        "RTF",
        vec![text(), Item::Rtf(b"{\\rtf1 TT-MARK}\0".to_vec())],
        &[rtf],
    );
    round_trip("DIB", vec![Item::Dib(dib.clone())], &[format::DIB]);
    round_trip(
        "PNG + DIB",
        vec![Item::Png(png), Item::Dib(dib)],
        &[png_format, format::DIB],
    );
    let files = vec![
        PathBuf::from(r"C:\TT-MARK\một.txt"),
        PathBuf::from(r"C:\TT-MARK\b.png"),
    ];
    round_trip(
        "file list",
        vec![Item::Files(files.clone())],
        &[format::FILES],
    );
    assert_eq!(clipboard::read(READ_TIMEOUT).expect("read").files, files);
    round_trip(
        "registered private format",
        vec![Item::Raw {
            format: custom,
            data: vec![1, 2, 3, 0, 255],
        }],
        &[custom],
    );
}

#[test]
#[ignore = "uses the real clipboard"]
fn s5_unfaithful_delayed_and_locked() {
    let Some(_desktop) = desktop() else { return };
    write_hidden(vec![Item::Raw {
        format: 0x200,
        data: vec![1; 8],
    }]);
    let private = snapshot();
    assert_eq!(private.problems, [Unfaithful::PrivateFormat(0x200)]);
    report("S5 CF_PRIVATEFIRST: detected as unfaithful");

    let big = register_format("TinyToys.Test.Big");
    write_hidden(vec![Item::Raw {
        format: big,
        data: vec![0; (64 << 20) + 1],
    }]);
    let over = snapshot();
    assert!(!over.is_faithful(), "over the limit must be unfaithful");
    report(&format!("S5 64 MB + 1: unfaithful {:?}", over.problems));

    let source = DelayedSource::start(Some(Duration::from_millis(300))).expect("source");
    let start = Instant::now();
    let delayed = snapshot();
    assert!(delayed.is_faithful(), "{:?}", delayed.problems);
    report(&format!(
        "S5 delayed rendering 300 ms: faithful after {} ms",
        start.elapsed().as_millis()
    ));
    drop(source);
    clipboard::restore(&delayed, None, READ_TIMEOUT).expect("restore");
    assert_eq!(clipboard_text().as_deref(), Some("TT-MARK delayed"));

    let holder = ClipboardHolder::hold(Duration::from_millis(200)).expect("holder");
    let start = Instant::now();
    assert!(
        clipboard::read(READ_TIMEOUT).is_ok(),
        "a short lock must be retried"
    );
    report(&format!(
        "S5 lock of 200 ms: read succeeded after {} ms",
        start.elapsed().as_millis()
    ));
    drop(holder);
    let holder = ClipboardHolder::hold(Duration::from_secs(5)).expect("holder");
    let start = Instant::now();
    let locked = clipboard::read(READ_TIMEOUT);
    assert!(matches!(locked, Err(ClipboardError::Busy)), "{locked:?}");
    report(&format!(
        "S5 long lock: Busy after {} ms",
        start.elapsed().as_millis()
    ));
    drop(holder);
}

#[test]
#[ignore = "uses the real clipboard"]
fn s5_failed_and_stale_writes() {
    let Some(_desktop) = desktop() else { return };
    write_hidden(vec![Item::Text("TT-MARK original".into())]);
    let original = snapshot();

    let stale = clipboard::write(
        vec![Item::Text("TT-MARK stale".into())],
        Retention::Temporary,
        &original.privacy,
        Some(original.sequence.wrapping_sub(1)),
        READ_TIMEOUT,
    );
    assert!(matches!(stale, Err(ClipboardError::Changed)), "{stale:?}");
    assert_eq!(clipboard_text().as_deref(), Some("TT-MARK original"));

    // Format 0 is refused by `SetClipboardData`, after the text went in.
    let broken = clipboard::write(
        vec![
            Item::Text("TT-MARK partial".into()),
            Item::Raw {
                format: 0,
                data: vec![1],
            },
        ],
        Retention::Temporary,
        &original.privacy,
        Some(original.sequence),
        READ_TIMEOUT,
    );
    let Err(ClipboardError::Modified { sequence }) = broken else {
        panic!("expected Modified, got {broken:?}");
    };
    assert!(
        clipboard::read(READ_TIMEOUT).expect("read").is_empty(),
        "partial clipboard"
    );
    let restored = clipboard::restore(&original, Some(sequence), READ_TIMEOUT).expect("restore");
    assert!(matches!(restored, Restored::Done(_)), "{restored:?}");
    assert_eq!(clipboard_text().as_deref(), Some("TT-MARK original"));
    report("S5 stale write refused; failed write left nothing and was restored");
}
