//! Made-up content for each state of the popup, shared by the example and the desktop tests.

use std::cell::RefCell;
use std::rc::Rc;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use tt_core::convert::Format;
use tt_core::{Appearance, Rgb};

use crate::popup::{
    Current, HistoryRow, HistoryState, Popup, PopupError, PopupEvent, PreviewTarget, RowKind,
};

/// Every state that [`open`] knows.
pub(crate) const STATES: [&str; 9] = [
    "current",
    "warning",
    "private",
    "empty",
    "history",
    "history-off",
    "history-unreadable",
    "history-empty",
    "loading",
];

const SAMPLE: &str = "Ghi chú: gửi báo cáo cho đội Đà Nẵng trước 5 giờ chiều 😀👍\n\
    中文：剪贴板历史记录测试\n\
    日本語：クリップボードの履歴 ✨📋 한글\n\
    Người dùng ĐỨNG, ưỡn, ỷ lại (NFD: e\u{0302}\u{0301}) ❤️ 🇻🇳 👩‍💻\n\
    A long line that has to wrap because it does not fit the width of the preview box.\n\
    Line six of the text\nLine seven is not shown";

pub(crate) type Shared = Rc<RefCell<Option<Popup>>>;

pub(crate) fn appearance(dark: bool) -> Appearance {
    Appearance {
        dark,
        accent: Rgb(0x00, 0x5F, 0xB8),
        high_contrast: None,
    }
}

pub(crate) fn current(state: &str) -> Current {
    let empty = state == "empty";
    let private = state == "private";
    let formats = if empty {
        Vec::new()
    } else if private {
        vec![Format::PlainText, Format::Json, Format::NoLineBreaks]
    } else {
        Format::ALL.to_vec()
    };
    Current {
        source: if empty {
            "Empty"
        } else {
            "HTML text, 412 characters"
        }
        .into(),
        formats,
        private,
        cannot_restore: state == "warning",
        message: empty.then(|| "Clipboard is empty.".into()),
        collected: if state == "warning" { 3 } else { 0 },
    }
}

fn thumbnail() -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(96, 64);
    for (at, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (at % 96, at / 96);
        *pixel = if y > 40 + (x % 32) / 2 {
            Rgba8Pixel::new(0x5F, 0x8A, 0x74, 255)
        } else {
            Rgba8Pixel::new(0xCF, 0xE0, 0xF2, 255)
        };
    }
    buffer
}

fn row(id: usize, kind: RowKind, time: &str, preview: &str) -> HistoryRow {
    HistoryRow {
        id: id.to_string(),
        kind,
        preview: preview.into(),
        time: time.into(),
        thumbnail: (kind == RowKind::Image).then(thumbnail),
    }
}

/// 25 items, as many as Windows keeps.
fn rows() -> Vec<HistoryRow> {
    let mut rows = vec![
        row(1, RowKind::Html, "Now", SAMPLE),
        row(2, RowKind::Image, "2 min", "Image, 1280 x 720"),
        row(
            3,
            RowKind::Text,
            "6 min",
            "中文：剪贴板 日本語：履歴 😀✨ Đà Nẵng",
        ),
        row(
            4,
            RowKind::Text,
            "14 min",
            "cargo test --workspace -- --nocapture",
        ),
        row(
            5,
            RowKind::Text,
            "48 min",
            "fn retry(id: &str) {\n    for n in 1..=3 {}\n}",
        ),
        row(6, RowKind::Text, "09:41", "INV-2026-00418"),
        row(
            7,
            RowKind::Text,
            "Yesterday",
            "{\"retries\":3,\"delayMs\":500}",
        ),
    ];
    rows.extend((8..=25).map(|n| {
        let kind = if n % 5 == 0 {
            RowKind::Image
        } else {
            RowKind::Text
        };
        row(
            n,
            kind,
            "Yesterday",
            &format!("https://example.com/notes/{n}"),
        )
    }));
    rows
}

fn history(state: &str) -> Option<HistoryState> {
    match state {
        "loading" => None,
        "history-off" => Some(HistoryState::Off),
        "history-unreadable" => Some(HistoryState::Unreadable),
        "history-empty" => Some(HistoryState::Items(Vec::new())),
        _ => Some(HistoryState::Items(rows())),
    }
}

fn preview_of(target: &PreviewTarget) -> String {
    let format = match target {
        PreviewTarget::Current(format) => Some(*format),
        PreviewTarget::Item { format, .. } => *format,
    };
    match format {
        Some(Format::Json) => "[\n  \"Ghi chú: Đà Nẵng 😀\",\n  \"中文\"\n]".into(),
        Some(Format::TextFile) => format!("TinyToys_20261226_0941.txt\n{SAMPLE}"),
        Some(Format::PngFile) => "TinyToys_20261226_0941.png".into(),
        _ => SAMPLE.into(),
    }
}

/// Answers the popup as the engine would.
pub(crate) fn answer(popup: &Popup, state: &str, event: &PopupEvent) {
    match event {
        PopupEvent::PreviewWanted(target) => popup.set_preview(target, Ok(preview_of(target))),
        PopupEvent::HistoryOpened => {
            if let Some(history) = history(state) {
                popup.set_history(history);
            }
        }
        PopupEvent::ItemOpened(id) => {
            let formats = if id == "2" {
                vec![Format::PngFile]
            } else {
                Format::ALL[..6].to_vec()
            };
            popup.set_item_formats(id, formats);
        }
        PopupEvent::ClearCollection => popup.set_collected(0),
        _ => {}
    }
}

/// Opens the popup of one state into `slot`; `seen` gets every event.
pub(crate) fn open(
    slot: &Shared,
    state: &'static str,
    dark: bool,
    seen: impl Fn(&PopupEvent) + 'static,
) -> Result<(), PopupError> {
    let weak = Rc::downgrade(slot);
    let popup = Popup::open(current(state), &appearance(dark), move |event| {
        if let Some(slot) = weak.upgrade()
            && let Some(popup) = slot.borrow().as_ref()
        {
            answer(popup, state, &event);
        }
        seen(&event);
    })?;
    *slot.borrow_mut() = Some(popup);
    Ok(())
}
