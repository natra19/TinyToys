//! Component tests: states, keys, the toolbar, checkboxes, menus and All notes, without a
//! native window.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery, ElementRoot, mock_elapsed_time};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, SharedString};
use tt_core::Appearance;
use tt_core::notes::NoteColor;
use tt_core::notes::place::Rect;

use super::{Guard, NoteEvent, NoteView, NoteWindow};

mod full;
mod links;
mod list;
mod note;
mod render;
mod shots;

pub(super) const LIGHT: Appearance = Appearance {
    dark: false,
    accent: tt_core::Rgb(0, 0x5f, 0xb8),
    high_contrast: None,
};

pub(super) fn guard() -> Guard {
    Rc::new(|run| run())
}

/// Events and the zero-delay work that follows them.
pub(super) fn settle() {
    for _ in 0..4 {
        mock_elapsed_time(Duration::from_millis(50));
    }
}

pub(super) struct Note {
    pub window: NoteWindow,
    seen: Rc<RefCell<Vec<NoteEvent>>>,
}

pub(super) fn view(text: &str) -> NoteView {
    NoteView {
        text: text.into(),
        color: NoteColor::Straw,
        text_size: 14,
        pinned: false,
        rolled: false,
        rect: Rect {
            x: 0,
            y: 0,
            width: 280,
            height: 240,
        },
        editing: false,
        activate: true,
        not_saved: false,
    }
}

pub(super) fn open(view: NoteView) -> Note {
    i_slint_backend_testing::init_no_event_loop();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let window = NoteWindow::open(view, &LIGHT, guard(), move |event| {
        log.borrow_mut().push(event);
    })
    .expect("a note window");
    window
        .inner
        .ui
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    settle();
    Note { window, seen }
}

impl Note {
    pub fn events(&self) -> Vec<NoteEvent> {
        settle();
        self.seen.take()
    }

    /// The text of the last change that was reported.
    pub fn changed(&self) -> Option<String> {
        self.events()
            .into_iter()
            .rev()
            .find_map(|event| match event {
                NoteEvent::TextChanged(text) => Some(text),
                _ => None,
            })
    }

    pub fn press(&self, key: impl Into<SharedString>) {
        press(self.window.inner.ui.window(), key.into());
    }

    /// A key with Ctrl, and Shift when `shift`.
    pub fn chord(&self, shift: bool, key: impl Into<SharedString>) {
        let window = self.window.inner.ui.window();
        let held: &[Key] = if shift {
            &[Key::Control, Key::Shift]
        } else {
            &[Key::Control]
        };
        for key in held {
            window.dispatch_event(WindowEvent::KeyPressed {
                text: (*key).into(),
            });
        }
        press(window, key.into());
        for key in held {
            window.dispatch_event(WindowEvent::KeyReleased {
                text: (*key).into(),
            });
        }
    }

    pub fn find(&self, id: &str) -> ElementHandle {
        find(&self.window.inner.ui, id).unwrap_or_else(|| panic!("no element {id}"))
    }

    pub fn has(&self, id: &str) -> bool {
        find(&self.window.inner.ui, id).is_some()
    }

    pub fn click(&self, id: &str) {
        self.find(id).mock_single_click(PointerEventButton::Left);
        settle();
    }
}

pub(super) fn press(window: &slint::Window, text: SharedString) {
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

pub(super) fn find(root: &impl ElementRoot, id: &str) -> Option<ElementHandle> {
    let id = id.to_owned();
    ElementQuery::from_root(root)
        .match_predicate(move |e| e.accessible_id().is_some_and(|found| found == id.as_str()))
        .find_first()
}

pub(super) fn labelled(root: &impl ElementRoot, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(root, label).next()
}
