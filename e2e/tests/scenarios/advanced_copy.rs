//! What the Advanced Copy scenarios share: settings, the clipboard, targets, popup, notices.
//!
//! Clipboard rule: every write here carries the exclusion format, so nothing a test writes
//! reaches the clipboard history. Content is only compared, never printed.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use e2e::{App, Desk, Window, notices_of, wait_for, wait_until, windows_of};
use tt_win::clipboard::{
    self, Item, Privacy, READ_TIMEOUT, Retention, cf_html, register_format, sequence_number,
};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::test_support::{
    ClipboardGuard, EditKind, TestWindow, WindowOptions, chord, write_clipboard,
};

use crate::common::{CHORD, f_key};

/// F-keys of the shortcuts in [`settings`].
pub const POPUP: u16 = 1;
pub const PLAIN: u16 = 2;
pub const APPEND: u16 = 3;
pub const COPY_JOINED: u16 = 4;
pub const MARKDOWN: u16 = 5;
pub const JSON: u16 = 6;
pub const TXT_FILE: u16 = 7;
pub const HTML_FILE: u16 = 8;
pub const PNG_FILE: u16 = 9;
pub const CLEAR: u16 = 10;

/// Every Advanced Copy shortcut without Win; the other tools off. `extra` adds keys to
/// `[advanced_copy]`.
pub fn settings(extra: &str) -> String {
    let names = [
        "popup_hotkey",
        "plain_text_hotkey",
        "append_copy_hotkey",
        "copy_no_line_breaks_hotkey",
        "markdown_hotkey",
        "json_hotkey",
        "txt_file_hotkey",
        "html_file_hotkey",
        "png_file_hotkey",
        "clear_collection_hotkey",
    ];
    let mut text = String::from("[advanced_copy]\n");
    for (at, name) in names.iter().enumerate() {
        text += &format!("{name} = \"Ctrl+Alt+Shift+F{}\"\n", at + 1);
    }
    text += extra;
    for tool in ["always_on_top", "color_picker", "awake", "desk_notes"] {
        text += &format!("\n[{tool}]\nenabled = false\n");
    }
    text
}

/// The desktop and the user's clipboard, both given back on drop. Declare it before the app.
pub struct Bench {
    _clipboard: ClipboardGuard,
    pub desk: Desk,
}

impl Bench {
    /// For scenarios that bring their own bench; drop the guard before the desk.
    pub fn into_parts(self) -> (ClipboardGuard, Desk) {
        (self._clipboard, self.desk)
    }
}

impl Bench {
    /// `None` after printing `SKIPPED`.
    pub fn new(id: &'static str) -> Option<Self> {
        let desk = Desk::acquire(id)?;
        match ClipboardGuard::save() {
            Ok(guard) => Some(Self {
                _clipboard: guard,
                desk,
            }),
            Err(reason) => {
                desk.skip(&reason);
                None
            }
        }
    }

    /// An edit window in its own process, in front.
    #[track_caller]
    pub fn target(&self, kind: EditKind) -> TestWindow {
        let window = TestWindow::open(kind, WindowOptions::default()).expect("test window");
        front(&window);
        window
    }

    /// The hotkey with this F-key, pressed while `target` is in front.
    #[track_caller]
    pub fn hotkey(&self, target: &Target, number: u16) {
        chord(&self.desk.session, target, CHORD, f_key(number)).expect("hotkey");
    }

    #[track_caller]
    pub fn hotkey_in(&self, window: &TestWindow, number: u16) {
        front(window);
        self.hotkey(&window.target().expect("target"), number);
    }

    /// Opens the paste popup over `window`; returns once it has the keyboard. It opens on
    /// History, which lists the user's own items: launch the app `without_screenshots`, never
    /// dump the popup, and never press Enter or a digit there outside a filter on markers.
    #[track_caller]
    pub fn popup(&self, app: &App, window: &TestWindow) -> Window {
        self.hotkey_in(window, POPUP);
        wait_for("the popup to have the keyboard", || {
            popup_of(app).filter(|popup| popup.target().is_foreground())
        })
    }

    /// The popup on its Current view. A click on the tab does nothing when it is there already,
    /// also when the popup went there by itself.
    #[track_caller]
    pub fn popup_on_current(&self, app: &App, window: &TestWindow) -> Window {
        let popup = self.popup(app, window);
        popup.click(&self.desk, "popup-tab-current");
        wait_until("the Current view", || {
            popup.element("popup-tab-current").selected() == Some(true)
        });
        popup
    }

    /// Enter in History pastes one of the user's items: call this before an Enter that relies on
    /// the popup having opened on Current. The message names no content.
    #[track_caller]
    pub fn assert_on_current(&self, popup: &Window) {
        assert!(
            popup.element("popup-tab-current").selected() == Some(true),
            "the popup is not on Current: Enter not pressed"
        );
    }

    /// A hotkey pressed while a paste still waits to restore is queued or ignored, and nothing
    /// shows when that run has ended (the result may equal the original). So: the delay and a margin.
    pub fn settle(&self) {
        let_pass(Duration::from_millis(900));
    }

    /// A key without modifiers to the popup, which must have the focus by itself.
    #[track_caller]
    pub fn key(&self, popup: &Window, virtual_key: u16) {
        popup.press(&self.desk, Modifiers::NONE, virtual_key);
    }
}

#[track_caller]
pub fn front(window: &TestWindow) {
    wait_until("the test window to come to the front", || window.focus());
}

pub fn popup_of(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|window| window.try_element("popup-tab-current").is_some())
}

#[track_caller]
pub fn wait_popup_closed(app: &App) {
    wait_until("the popup to close", || popup_of(app).is_none());
}

/// Waits for a notice saying `text`. On failure names the notices seen instead: they hold the
/// app's own messages only.
#[track_caller]
pub fn wait_notice(app: &App, text: &str) {
    let start = Instant::now();
    let mut seen = BTreeSet::new();
    let mut slowest = Duration::ZERO;
    loop {
        let round = Instant::now();
        for window in notices_of(app.pid()) {
            if window.shows(text) {
                return;
            }
            seen.insert(window.dump().join("; "));
        }
        slowest = slowest.max(round.elapsed());
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "no notice {text:?}; notices seen: {seen:?}; slowest look {slowest:?}; windows: {:?}",
            e2e::window_report(app.pid())
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits for the window to hold `text` (line ends as `\n`, trailing ones ignored).
#[track_caller]
pub fn wait_text(window: &TestWindow, text: &str) {
    let start = Instant::now();
    while window.text().trim_end_matches('\n') != text {
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "the target holds {:?}, not {text:?}",
            window.text()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// An HTML clipboard item around `fragment`.
pub fn html(fragment: &str) -> Item {
    Item::Html(cf_html(fragment))
}

/// Public content, kept out of the history.
#[track_caller]
pub fn put(items: Vec<Item>) {
    write_clipboard(items).expect("clipboard write");
}

/// Content another program marked as excluded from monitoring: private to the app.
#[track_caller]
pub fn put_private(items: Vec<Item>) {
    let privacy = Privacy::excluded();
    clipboard::write(items, Retention::Normal, &privacy, None, READ_TIMEOUT)
        .expect("clipboard write");
}

/// An item of a registered format name.
pub fn raw(name: &str, data: &[u8]) -> Item {
    Item::Raw {
        format: register_format(name),
        data: data.to_vec(),
    }
}

/// Every format with its bytes, apart from the privacy and marker formats.
#[derive(PartialEq, Eq)]
pub struct Formats(Vec<(u32, Vec<u8>)>);

#[track_caller]
pub fn formats() -> Formats {
    let snapshot = clipboard::snapshot(READ_TIMEOUT).expect("snapshot");
    let formats = snapshot.formats.into_iter();
    Formats(formats.map(|f| (f.id, f.data)).collect())
}

/// Waits for the clipboard to hold exactly `before` again.
#[track_caller]
pub fn wait_restored(before: &Formats) {
    wait_until("the clipboard to be restored", || {
        clipboard::snapshot(READ_TIMEOUT).is_ok_and(|now| {
            now.formats.len() == before.0.len()
                && now
                    .formats
                    .iter()
                    .zip(&before.0)
                    .all(|(a, (id, data))| a.id == *id && a.data == *data)
        })
    });
}

pub fn clipboard_text() -> Option<String> {
    clipboard::read(READ_TIMEOUT).ok()?.text
}

pub fn clipboard_private() -> bool {
    clipboard::read(READ_TIMEOUT).is_ok_and(|content| content.privacy.is_private())
}

/// Lets `time` pass before asserting that something did not happen.
pub fn let_pass(time: Duration) {
    std::thread::sleep(time);
}

/// That nothing has written to the clipboard since `sequence`.
#[track_caller]
pub fn assert_untouched(sequence: u32) {
    assert_eq!(sequence_number(), sequence, "the clipboard was written");
}
