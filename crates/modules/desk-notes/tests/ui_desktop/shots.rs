//! Pictures of the note windows and All notes, light and dark.

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime};

use desk_notes::windows::Row;
use tt_core::notes::{NoteColor, NoteId};
use tt_win::test_support::{DesktopSession, move_mouse, screenshot, skip};
use tt_win::window_style::Point;

use crate::harness::{Note, open, open_list, px, view, window_titled};

const TEXT: &str = "# Việc hôm nay\n\
- [ ] Gửi báo cáo cho **chị Hằng** trước 5 giờ chiều nay\n\
- [x] Mua *cà phê* và sữa\n\
- [ ] \n\
1. Một\n\
2. Hai\n\
- gạch đầu dòng\n  - thụt vào ~~bỏ~~\n\n\
Đường dẫn [tài liệu](https://example.com) và `mã lệnh`.\n\
> trích dẫn giữ nguyên\n\
Một đoạn rất dài bằng tiếng Việt để kiểm tra việc xuống dòng: nghiêng ngả, khúc khuỷu.";

fn folder() -> Option<PathBuf> {
    std::env::var_os("TT_NOTES_SHOTS").map(PathBuf::from)
}

fn picture(window: isize, name: &str) {
    if let Some(folder) = folder() {
        thread::sleep(Duration::from_millis(300));
        screenshot(window, &folder.join(format!("notes-{name}.png"))).expect("screenshot");
    }
}

fn hover(session: &DesktopSession, note: &Note) {
    let rect = note.rect();
    let at = Point {
        x: rect.x + rect.width / 2,
        y: rect.y + px(16),
    };
    move_mouse(session, at).expect("move");
    thread::sleep(Duration::from_millis(300));
}

fn park(session: &DesktopSession) {
    move_mouse(session, Point { x: 5, y: 5 }).expect("move");
}

fn note_states(session: &DesktopSession, dark: bool, theme: &str) {
    park(session);
    let reading = open(view(TEXT, (200, 100), (300, 460)), dark);
    picture(reading.handle, &format!("{theme}-reading"));
    hover(session, &reading);
    picture(reading.handle, &format!("{theme}-hover"));
    reading.click(session, "note-reading");
    park(session);
    picture(reading.handle, &format!("{theme}-editing"));
    reading.click(session, "note-more");
    let menu = window_titled("Note menu");
    picture(menu, &format!("{theme}-menu"));
    tt_win::focus::Target::from_window(reading.handle)
        .expect("note")
        .activate();
    thread::sleep(Duration::from_millis(400));
    reading.click(session, "note-colour");
    let picker = window_titled("Note colour");
    picture(picker, &format!("{theme}-picker"));
    drop(reading);

    let mut narrow = view(TEXT, (200, 100), (180, 200));
    narrow.editing = true;
    let narrow = open(narrow, dark);
    park(session);
    picture(narrow.handle, &format!("{theme}-narrow"));
    narrow.click(session, "note-format-more");
    picture(window_titled("Note menu"), &format!("{theme}-overflow"));
    drop(narrow);

    let mut rolled = view(TEXT, (200, 100), (280, 240));
    rolled.rolled = true;
    rolled.pinned = true;
    rolled.not_saved = true;
    let rolled = open(rolled, dark);
    park(session);
    picture(rolled.handle, &format!("{theme}-rolled"));
    drop(rolled);

    for (at, color) in NoteColor::ALL.into_iter().enumerate() {
        let mut note = view(
            "Màu giấy\n- [x] xong\n- [ ] chưa\n[liên kết](https://example.com)",
            (200, 100),
            (200, 150),
        );
        note.color = color;
        note.editing = at == 5;
        let note = open(note, dark);
        park(session);
        picture(note.handle, &format!("{theme}-colour-{}", color.key()));
    }
}

fn row(digit: u8, title: &str, second: &str) -> Row {
    let id: NoteId = format!("20261226-10000{digit}-00a{digit}")
        .parse()
        .expect("an id");
    Row {
        id,
        color: NoteColor::ALL[usize::from(digit) % 6],
        title: title.into(),
        second: second.into(),
        progress: (digit == 1).then_some((2, 5)),
        edited: SystemTime::now().checked_sub(Duration::from_secs(u64::from(digit) * 50_000)),
        open: digit < 3,
        pinned: digit == 1,
        unreadable: digit == 4,
        body: title.into(),
    }
}

fn list_states(session: &DesktopSession, dark: bool, theme: &str) {
    park(session);
    let rows = vec![
        row(
            1,
            "Việc hôm nay",
            "Gửi báo cáo cho chị Hằng trước 5 giờ chiều",
        ),
        row(2, "Đi chợ", "sữa tươi"),
        row(
            3,
            "Một tiêu đề rất dài bằng tiếng Việt để kiểm tra việc cắt bớt chữ ở cuối dòng",
            "",
        ),
        row(4, "", ""),
    ];
    let list = open_list(rows, vec![row(5, "Ghi chú cũ", "đã xoá")], dark);
    picture(list.handle, &format!("{theme}-list"));
    let target = tt_win::focus::Target::from_window(list.handle).expect("list");
    let tab = crate::harness::element(
        list.handle,
        uiautomation::types::UIProperty::AutomationId,
        "notes-tab-trash",
    );
    tt_win::test_support::click(session, &target, crate::harness::centre(&tab)).expect("click");
    picture(list.handle, &format!("{theme}-trash"));
    drop(list);
    let empty = open_list(Vec::new(), Vec::new(), dark);
    picture(empty.handle, &format!("{theme}-list-empty"));
}

#[test]
#[ignore = "opens windows and moves the mouse"]
fn pictures() {
    if folder().is_none() {
        skip("TT_NOTES_SHOTS is not set");
        return;
    }
    let session = match DesktopSession::acquire() {
        Ok(session) => session,
        Err(error) => return skip(&error.to_string()),
    };
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        note_states(&session, dark, theme);
        list_states(&session, dark, theme);
    }
}
