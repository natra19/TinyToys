//! DN-02 and DN-03: notes from the clipboard, and private content.

use std::fs;
use std::path::Path;
use std::time::Duration;

use e2e::{App, wait_until};
use tt_win::clipboard::{Item, sequence_number};

use crate::advanced_copy::{assert_untouched, html, let_pass, put, put_private, wait_notice};
use crate::desk_notes::*;

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&[90; 12]).expect("png data");
    drop(writer);
    bytes
}

#[test]
#[ignore = "uses the real desktop"]
fn dn02_note_from_clipboard() {
    let Some(notes) = Notes::with_clipboard("DN-02") else {
        return;
    };
    let app = App::launch("DN-02", &settings());

    let plain = "Ghi chú 🎉\r\n  <b>not html</b>\r\n\r\ncuối";
    put(vec![Item::Text(plain.into())]);
    let note = notes.open_new(&app, FROM_CLIPBOARD);
    let id = only_note(&app);
    wait_body(&app, &id, plain);
    notes.ctrl(&note, 'W');
    wait_notes(&app, 0);

    put(vec![
        Item::Text("ignored".into()),
        html("<h2>Title</h2><p>a <b>bold</b> <a href=\"https://a.example/\">link</a></p>"),
    ]);
    notes.open_new(&app, FROM_CLIPBOARD);
    wait_until("the second file", || {
        ids_in(&notes_dir(app.data_dir())).len() == 2
    });
    let ids = ids_in(&notes_dir(app.data_dir()));
    let new = ids.iter().find(|other| **other != id).expect("new note");
    wait_body(
        &app,
        new,
        "## Title\r\n\r\na **bold** [link](https://a.example/)",
    );

    for (content, message) in [
        (Vec::new(), "Clipboard is empty."),
        (vec![Item::Png(png())], "Clipboard has no text."),
    ] {
        if content.is_empty() {
            tt_win::clipboard::clear(tt_win::clipboard::READ_TIMEOUT).expect("clear");
        } else {
            put(content);
        }
        let sequence = sequence_number();
        notes.hotkey(FROM_CLIPBOARD);
        wait_notice(&app, message);
        assert_untouched(sequence);
        assert_eq!(ids_in(&notes_dir(app.data_dir())).len(), 2, "{message}");
    }
}

/// Files under `folder` whose bytes hold `secret`.
pub fn files_holding(folder: &Path, secret: &str) -> usize {
    let mut found = 0;
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found += files_holding(&path, secret);
        } else if let Ok(bytes) = fs::read(&path) {
            found += usize::from(bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
        }
    }
    found
}

#[test]
#[ignore = "uses the real desktop"]
fn dn03_private_content_never_reaches_a_note_or_the_log() {
    let Some(notes) = Notes::with_clipboard("DN-03") else {
        return;
    };
    let app = App::launch("DN-03", &settings());
    let secret = "TT-SECRET-7f3a";
    put_private(vec![
        Item::Text(secret.into()),
        html("<b>TT-SECRET-7f3a</b>"),
    ]);

    notes.hotkey(FROM_CLIPBOARD);
    wait_notice(&app, "Private content isn't saved to notes.");
    assert!(note_windows(&app).is_empty());
    assert!(ids_in(&notes_dir(app.data_dir())).is_empty());

    let note = notes.open_new(&app, NEW);
    notes.write(&note, "kept ");
    let id = only_note(&app);
    wait_body(&app, &id, "kept ");
    for (modifiers, key) in [
        (CTRL, u16::from(b'V')),
        (CTRL_SHIFT, u16::from(b'V')),
        // Shift+Insert
        (
            tt_win::input::Modifiers {
                shift: true,
                ..tt_win::input::Modifiers::NONE
            },
            0x2D,
        ),
    ] {
        notes.key(&note, modifiers, key);
        let_pass(Duration::from_millis(1200));
        wait_body(&app, &id, "kept ");
        assert!(!note.shows(secret), "pasted");
    }
    assert_eq!(files_holding(app.data_dir(), secret), 0, "stored or logged");

    // the same keys paste content that is not private
    put(vec![Item::Text("TT-PUBLIC".into())]);
    notes.ctrl(&note, 'V');
    wait_body(&app, &id, "kept TT-PUBLIC");
    assert!(!app.log().contains("TT-PUBLIC"), "note text in the log");
}
