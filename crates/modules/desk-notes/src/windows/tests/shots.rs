//! Every drawn state of the note windows and All notes through the real software renderer,
//! into a buffer instead of a screen, in both themes. `TT_SHOTS=<folder>` also writes them as
//! PNG files.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::Appearance;
use tt_core::notes::NoteColor;

use super::{LIGHT, guard, view};
use crate::windows::ui::ListTab;
use crate::windows::{AllNotesWindow, NoteView, NoteWindow, Row};

const TEXT: &str = "# Việc hôm nay\n\
- [ ] Gửi báo cáo cho **chị Hằng** trước 5 giờ chiều nay\n\
- [x] Mua *cà phê* và sữa\n\
1. Một\n\
- gạch đầu dòng\n\n\
Đường dẫn [tài liệu](https://example.com) và `mã lệnh`.";

/// A new screen for every window, and a clock that only moves when the test says so.
struct Headless {
    made: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    now: Rc<Cell<Duration>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.made.borrow_mut().push(screen.clone());
        Ok(screen)
    }

    fn duration_since_start(&self) -> Duration {
        self.now.get()
    }
}

struct Screens {
    made: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    now: Rc<Cell<Duration>>,
}

impl Screens {
    /// Once per thread.
    fn new() -> Self {
        let screens = Self {
            made: Rc::default(),
            now: Rc::default(),
        };
        let platform = Headless {
            made: screens.made.clone(),
            now: screens.now.clone(),
        };
        slint::platform::set_platform(Box::new(platform)).expect("a new thread");
        screens
    }

    /// Lets timers and animations run, then draws the window made `at`th.
    fn draw(&self, at: usize, size: (u32, u32)) -> Vec<Rgb8Pixel> {
        let screen = self.made.borrow()[at].clone();
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        screen.set_size(PhysicalSize::new(size.0, size.1));
        let mut buffer = vec![Rgb8Pixel::default(); (size.0 * size.1) as usize];
        for _ in 0..6 {
            self.now.set(self.now.get() + Duration::from_millis(100));
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, size.0 as usize);
            });
        }
        buffer
    }

    fn save(&self, at: usize, size: (u32, u32), name: &str) {
        let buffer = self.draw(at, size);
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, size.0, size.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}

fn appearance(dark: bool) -> Appearance {
    Appearance { dark, ..LIGHT }
}

fn open(start: NoteView, dark: bool) -> NoteWindow {
    NoteWindow::open(start, &appearance(dark), guard(), |_| {}).expect("a note window")
}

fn start(color: NoteColor, editing: bool) -> NoteView {
    let mut start = view(TEXT);
    start.color = color;
    start.editing = editing;
    start
}

/// One picture of a note window; `change` sets what the window shows before it.
fn note(name: &str, dark: bool, size: (u32, u32), view: NoteView, change: fn(&NoteWindow)) {
    let name = name.to_owned();
    run(dark, move |screens, theme| {
        let note = open(view, theme);
        note.inner.ui.set_hovered(true);
        change(&note);
        screens.save(0, size, &format!("{name}-{}", word(theme)));
    });
}

/// A note with a menu or the colour picker, which is the second window.
fn popup(name: &str, dark: bool, size: (u32, u32), view: NoteView, show: fn(&NoteWindow)) {
    let name = name.to_owned();
    run(dark, move |screens, theme| {
        let note = open(view, theme);
        screens.draw(0, (280, 320));
        show(&note);
        screens.save(1, size, &format!("{name}-{}", word(theme)));
    });
}

fn word(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

/// A platform can be set once per thread.
fn run(dark: bool, job: impl FnOnce(&Screens, bool) + Send + 'static) {
    std::thread::spawn(move || job(&Screens::new(), dark))
        .join()
        .expect("drawn");
}

fn note_states(dark: bool) {
    let reading = start(NoteColor::Straw, false);
    note("note-reading", dark, (280, 320), reading.clone(), |_| {});
    let mut pinned = start(NoteColor::Straw, true);
    pinned.pinned = true;
    note("note-editing", dark, (300, 320), pinned, |_| {});
    let mut rolled = reading.clone();
    rolled.rolled = true;
    note("note-rolled", dark, (280, 32), rolled.clone(), |_| {});
    rolled.color = NoteColor::Lilac;
    rolled.pinned = true;
    rolled.not_saved = true;
    note("note-rolled-unsaved", dark, (280, 32), rolled, |note| {
        note.inner.ui.set_hovered(false);
    });
    let narrow = start(NoteColor::Clay, true);
    note("note-narrow", dark, (180, 300), narrow.clone(), |_| {});
    popup(
        "note-menu",
        dark,
        (236, 246),
        start(NoteColor::Sage, false),
        |note| note.inner.ui.invoke_more_menu(150.0),
    );
    popup("note-overflow", dark, (236, 176), narrow, |note| {
        note.inner.ui.invoke_more_format(40.0, 4);
    });
    popup("note-colour", dark, (164, 120), reading, |note| {
        note.inner.ui.invoke_color_menu(170.0);
    });
}

fn row(digit: u8, color: NoteColor, title: &str, second: &str) -> Row {
    Row {
        id: format!("20261226-10000{digit}-00a{digit}")
            .parse()
            .expect("an id"),
        color,
        title: title.into(),
        second: second.into(),
        progress: (digit == 1 || digit == 4).then_some((2, 5)),
        edited: SystemTime::now().checked_sub(Duration::from_secs(u64::from(digit) * 50_000)),
        open: digit < 4,
        pinned: digit == 3,
        unreadable: false,
        body: title.into(),
    }
}

/// One picture of All notes; `change` brings the window into the state.
fn list(name: &str, dark: bool, empty: bool, change: fn(&AllNotesWindow)) {
    let name = name.to_owned();
    run(dark, move |screens, theme| {
        let list = AllNotesWindow::open(&appearance(theme), guard(), |_| {}).expect("the list");
        if !empty {
            list.set_rows(vec![
                row(1, NoteColor::Straw, "Release 2.4", "Freeze the branch"),
                row(
                    2,
                    NoteColor::Mist,
                    "Staging is flaky",
                    "Restart the worker:",
                ),
                row(3, NoteColor::Clay, "Standup moved to 10:15", "Room 3.02"),
                row(4, NoteColor::Sage, "Ghi chú họp nhóm", "Đặt phòng họp"),
                row(5, NoteColor::Lilac, "Git, the ones I forget", ""),
            ]);
        }
        let trash = vec![
            row(
                6,
                NoteColor::Paper,
                "Ideas for the offsite",
                "Cooking class",
            ),
            row(7, NoteColor::Sage, "Old shopping list", "milk, eggs"),
        ];
        list.set_trash(trash, 30);
        change(&list);
        screens.save(0, (720, 520), &format!("{name}-{}", word(theme)));
        screens.save(0, (420, 320), &format!("{name}-min-{}", word(theme)));
    });
}

fn list_states(dark: bool) {
    list("notes-selected", dark, false, |list| {
        list.inner.ui.set_current(1);
    });
    list("notes-no-match", dark, false, |list| {
        list.inner.ui.set_query("invoice".into());
        list.inner.ui.invoke_query_edited();
    });
    list("notes-empty", dark, true, |_| {});
    list("notes-trash", dark, false, |list| {
        list.inner.ui.invoke_tab_requested(ListTab::Trash);
        list.inner.ui.invoke_ask("20261226-100007-00a7".into());
    });
}

#[test]
fn every_note_state_draws() {
    note_states(false);
    note_states(true);
}

#[test]
fn every_list_state_draws() {
    list_states(false);
    list_states(true);
}

/// A note has colours of its own: the theme changes neither the paper nor what is on it,
/// at opening or later.
#[test]
fn a_note_looks_the_same_in_both_themes() {
    run(false, |screens, _| {
        let size = (280, 320);
        for color in NoteColor::ALL {
            let at = screens.made.borrow().len();
            let _light = open(start(color, false), false);
            let dark = open(start(color, false), true);
            let expected = screens.draw(at, size);
            assert!(screens.draw(at + 1, size) == expected, "{color:?}: opened");
            dark.set_appearance(&appearance(false));
            dark.set_appearance(&appearance(true));
            assert!(
                screens.draw(at + 1, size) == expected,
                "{color:?}: switched"
            );
        }
    });
}
