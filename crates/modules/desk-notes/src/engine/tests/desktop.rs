//! Windows, monitors and the clock, all made up.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use tt_core::convert::LocalTime;
use tt_core::notes::place::{Monitor, Rect};
use tt_core::notes::{NoteColor, TooLarge};
use tt_core::{Appearance, Rgb};

use crate::engine::{Desktop, ListSurface, Row, Surface, View};

#[derive(Clone)]
pub struct Window {
    pub view: View,
    pub focused: u32,
}

pub fn monitor(id: &str, x: i32, primary: bool) -> Monitor {
    Monitor {
        id: id.to_owned(),
        work: Rect {
            x,
            y: 0,
            width: 1920,
            height: 1040,
        },
        dpi: 96,
        primary,
    }
}

pub struct World {
    pub now: Instant,
    pub day: u8,
    pub cursor: (i32, i32),
    pub monitors: Vec<Monitor>,
    pub windows: BTreeMap<u64, Window>,
    pub rows: Vec<Row>,
    pub trash_rows: Vec<Row>,
    pub notices: Vec<String>,
    pub undo_offered: u32,
    /// How many times the tool's own settings page was asked of the app.
    pub settings_asks: u32,
    /// A note with this text gets no window, as when drawing it panics.
    pub broken: Option<String>,
    pub returned: Vec<Option<isize>>,
}

impl Default for World {
    fn default() -> Self {
        World {
            now: Instant::now(),
            day: 1,
            cursor: (100, 100),
            monitors: vec![monitor("main", 0, true)],
            windows: BTreeMap::new(),
            rows: Vec::new(),
            trash_rows: Vec::new(),
            notices: Vec::new(),
            undo_offered: 0,
            settings_asks: 0,
            broken: None,
            returned: Vec::new(),
        }
    }
}

pub struct FakeNote {
    world: Rc<RefCell<World>>,
    serial: u64,
}

impl FakeNote {
    fn set(&self, change: impl FnOnce(&mut Window)) {
        if let Some(window) = self.world.borrow_mut().windows.get_mut(&self.serial) {
            change(window);
        }
    }
}

impl Drop for FakeNote {
    fn drop(&mut self) {
        self.world.borrow_mut().windows.remove(&self.serial);
    }
}

impl Surface for FakeNote {
    fn text(&self) -> String {
        let world = self.world.borrow();
        let window = world.windows.get(&self.serial);
        window.map_or_else(String::new, |w| w.view.text.clone())
    }
    fn set_text(&self, text: &str) {
        self.set(|w| w.view.text = text.to_owned());
    }
    fn set_color(&self, color: NoteColor) {
        self.set(|w| w.view.color = color);
    }
    fn set_text_size(&self, size: u8) {
        self.set(|w| w.view.text_size = size);
    }
    fn set_pinned(&self, pinned: bool) {
        self.set(|w| w.view.pinned = pinned);
    }
    fn set_rolled(&self, rolled: bool) {
        self.set(|w| w.view.rolled = rolled);
    }
    fn set_not_saved(&self, not_saved: bool) {
        self.set(|w| w.view.not_saved = not_saved);
    }
    fn set_rect(&self, rect: Rect) {
        self.set(|w| w.view.rect = rect);
    }
    fn set_appearance(&self, _: &Appearance) {}
    fn focus(&self) {
        self.set(|w| w.focused += 1);
    }
    fn insert_text(&self, text: &str) -> Result<(), TooLarge> {
        self.set(|w| w.view.text.push_str(text));
        Ok(())
    }
    fn window_id(&self) -> Option<isize> {
        isize::try_from(self.serial).ok()
    }
}

pub struct FakeList(Rc<RefCell<World>>);

impl ListSurface for FakeList {
    fn set_rows(&self, rows: Vec<Row>) {
        self.0.borrow_mut().rows = rows;
    }
    fn set_trash(&self, rows: Vec<Row>, _: u32) {
        self.0.borrow_mut().trash_rows = rows;
    }
    fn set_appearance(&self, _: &Appearance) {}
    fn focus(&self) {}
}

pub struct FakeDesktop(pub Rc<RefCell<World>>);

impl Desktop for FakeDesktop {
    type Note = FakeNote;
    type List = FakeList;

    fn open_note(&self, serial: u64, view: View) -> Result<FakeNote, String> {
        let broken = self.0.borrow().broken.clone();
        if broken.is_some_and(|text| view.text == text) {
            return Err("cannot be drawn".to_owned());
        }
        let window = Window { view, focused: 0 };
        self.0.borrow_mut().windows.insert(serial, window);
        Ok(FakeNote {
            world: self.0.clone(),
            serial,
        })
    }
    fn open_list(&self) -> Result<FakeList, String> {
        Ok(FakeList(self.0.clone()))
    }
    fn cursor(&self) -> (i32, i32) {
        self.0.borrow().cursor
    }
    fn monitors(&self) -> Vec<Monitor> {
        self.0.borrow().monitors.clone()
    }
    fn now(&self) -> LocalTime {
        let day = self.0.borrow().day;
        LocalTime {
            year: 2026,
            month: 1 + (day - 1) / 28,
            day: 1 + (day - 1) % 28,
            hour: 12,
            minute: 0,
            second: 0,
        }
    }
    fn instant(&self) -> Instant {
        self.0.borrow().now
    }
    fn foreground(&self) -> Option<isize> {
        Some(42)
    }
    fn return_focus(&self, _: Option<isize>, remembered: Option<isize>) {
        self.0.borrow_mut().returned.push(remembered);
    }
    fn appearance(&self) -> Appearance {
        let black = Rgb(0, 0, 0);
        Appearance {
            dark: false,
            accent: black,
            high_contrast: None,
        }
    }
    fn notice(&self, text: &str) {
        self.0.borrow_mut().notices.push(text.to_owned());
    }
    fn notice_undo(&self, text: &str) {
        let mut world = self.0.borrow_mut();
        world.notices.push(text.to_owned());
        world.undo_offered += 1;
    }
    fn open_settings(&self) {
        self.0.borrow_mut().settings_asks += 1;
    }
    fn status_changed(&self) {}
}
