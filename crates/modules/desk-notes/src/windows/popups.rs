//! The More menu, the formatting overflow and the colour picker, each a window of its own.

use std::rc::Rc;
use std::time::Duration;

use slint::platform::Key;
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{
    ComponentHandle, Image, Model, ModelRc, PhysicalPosition, SharedString, Timer, VecModel,
};
use tt_core::notes::place::STRIP_HEIGHT;
use tt_core::notes::{MAX_TEXT_SIZE, MIN_TEXT_SIZE, NoteColor};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::window_style::{Point, Rect, monitor_at, move_window, window_rect};

use super::note::{FORMATS, Inner, ui_color};
use super::ui::{Icons, MenuRow, MenuWindowUi, PickerWindowUi, Tokens};
use super::{NoteEvent, native};

mod picker;

/// What a menu row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    New,
    NewChecklist,
    TextSize,
    CopyAll,
    AllNotes,
    Settings,
    Delete,
    Format(usize),
}

pub(super) enum Popup {
    Menu { ui: MenuWindowUi, items: Vec<Item> },
    Picker(PickerWindowUi),
}

impl Popup {
    pub(super) fn window(&self) -> &slint::Window {
        match self {
            Popup::Menu { ui, .. } => ui.window(),
            Popup::Picker(ui) => ui.window(),
        }
    }
}

fn icon(ui: &MenuWindowUi, item: Item) -> Image {
    let icons = ui.global::<Icons<'_>>();
    match item {
        Item::New => icons.get_add(),
        Item::NewChecklist | Item::Format(6) => icons.get_task_list_square_ltr(),
        Item::TextSize => icons.get_text_font_size(),
        Item::CopyAll => icons.get_copy(),
        Item::AllNotes => icons.get_apps_list(),
        Item::Settings => icons.get_settings(),
        Item::Delete => icons.get_delete(),
        Item::Format(0) => icons.get_text_bold(),
        Item::Format(1) => icons.get_text_italic(),
        Item::Format(2) => icons.get_text_strikethrough(),
        Item::Format(3) => icons.get_text_header(),
        Item::Format(4) => icons.get_text_bullet_list_ltr(),
        Item::Format(5) => icons.get_text_number_list_ltr(),
        Item::Format(7) => icons.get_link(),
        Item::Format(_) => icons.get_code(),
    }
}

fn is(text: &str, key: Key) -> bool {
    text == SharedString::from(key).as_str()
}

impl Inner {
    pub(super) fn close_popup(&self) {
        let popup = self.popup.borrow_mut().take();
        if let Some(popup) = popup
            && let Err(error) = popup.window().hide()
        {
            tracing::warn!(%error, "a menu was not closed");
        }
    }

    pub(super) fn close_popup_later(&self) {
        if self.popup.borrow().is_none() {
            return;
        }
        let this = self.this();
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(inner) = this.upgrade() {
                inner.close_popup();
            }
        });
    }

    /// Closes the menu from the keyboard or a choice: the note has the keyboard again.
    fn leave_popup(&self) {
        let this = self.this();
        // not from inside the menu's own callback
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(inner) = this.upgrade() {
                inner.close_popup();
                native::activate(inner.ui.window());
            }
        });
    }

    /// Below the strip, at `x` logical pixels in the note, inside the work area.
    fn place_popup(&self, window: &slint::Window, x: f32, above: bool) {
        let scale = self.window_scale();
        let origin = self.ui.window().position();
        let height = self.ui.window().size().height as i32;
        let at = Point {
            x: origin.x + (x * scale) as i32,
            y: origin.y + (STRIP_HEIGHT as f32 * scale) as i32,
        };
        window.set_position(PhysicalPosition::new(at.x, at.y));
        let size = window.size();
        let size = (size.width as i32, size.height as i32);
        let y = if above {
            origin.y + height - (36.0 * scale) as i32 - size.1
        } else {
            at.y
        };
        let mut target = Rect {
            x: at.x,
            y,
            width: size.0,
            height: size.1,
        };
        if let Ok(monitor) = monitor_at(at) {
            target = target.clamped_to(monitor.work);
        }
        window.set_position(PhysicalPosition::new(target.x, target.y));
    }

    fn show_popup(&self, popup: Popup, x: f32, above: bool) {
        self.close_popup();
        if let Err(error) = popup.window().show() {
            tracing::warn!(%error, "a menu was not opened");
            return;
        }
        self.place_popup(popup.window(), x, above);
        self.watch_popup(popup.window());
        let this = self.this();
        let settle = move |window: &slint::Window, handle: isize| {
            let Some(inner) = this.upgrade() else {
                return;
            };
            let appearance = *inner.appearance.borrow();
            let tokens = inner.ui.global::<Tokens<'_>>();
            native::dress(window, appearance.dark, tokens.get_raised());
            // the size is known once the window exists
            inner.place_popup(window, x, above);
            if let Ok(now) = window_rect(handle)
                && let Ok(monitor) = monitor_at(Point { x: now.x, y: now.y })
                && let Err(error) = move_window(handle, now.clamped_to(monitor.work))
            {
                tracing::warn!(%error, "a menu was not placed");
            }
            native::activate(window);
        };
        match &popup {
            Popup::Menu { ui, .. } => {
                native::when_made(ui.clone_strong(), move |ui, h| settle(ui.window(), h));
            }
            Popup::Picker(ui) => {
                native::when_made(ui.clone_strong(), move |ui, h| settle(ui.window(), h));
            }
        }
        *self.popup.borrow_mut() = Some(popup);
    }

    /// Losing the keyboard closes a menu; where it went decides whether the note lost it too.
    fn watch_popup(&self, window: &slint::Window) {
        let this = self.this();
        let mut had_focus = false;
        window.on_winit_window_event(move |_, event| {
            match event {
                WindowEvent::Focused(true) => had_focus = true,
                WindowEvent::Focused(false) if had_focus => {
                    let this = this.clone();
                    Timer::single_shot(Duration::from_millis(40), move || {
                        let Some(inner) = this.upgrade() else {
                            return;
                        };
                        inner.outbox.run(|| {
                            inner.close_popup();
                            if !native::is_foreground(inner.ui.window()) {
                                inner.lost_focus();
                            }
                        });
                    });
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }

    fn menu_row(&self, ui: &MenuWindowUi, item: Item) -> MenuRow {
        // (the row's complete id, label, shortcut)
        let (id, label, keys) = match item {
            Item::New => ("note-menu-new".into(), "New note", "Ctrl+N"),
            Item::NewChecklist => ("note-menu-new-checklist".into(), "New checklist", ""),
            Item::TextSize => ("note-menu-text-size".into(), "Text size", ""),
            Item::CopyAll => ("note-menu-copy-all".into(), "Copy all", ""),
            Item::AllNotes => ("note-menu-all-notes".into(), "All notes", "Ctrl+F"),
            Item::Settings => ("note-app-settings".into(), "Desk Notes settings", ""),
            Item::Delete => ("note-menu-delete".into(), "Delete", "Ctrl+D"),
            Item::Format(at) => {
                let (_, name, label, keys) = FORMATS[at.min(FORMATS.len() - 1)];
                (format!("note-menu-format-{name}"), label, keys)
            }
        };
        let size = self.ui.get_text_size();
        MenuRow {
            id: id.into(),
            label: label.into(),
            keys: keys.into(),
            icon: icon(ui, item),
            stepper: item == Item::TextSize,
            can_less: size > MIN_TEXT_SIZE.into(),
            can_more: size < MAX_TEXT_SIZE.into(),
        }
    }

    fn open_menu(&self, items: Vec<Item>, x: f32, above: bool) {
        let ui = match create_tool_window(ToolWindow::Active, MenuWindowUi::new) {
            Ok(ui) => ui,
            Err(error) => {
                tracing::warn!(%error, "a menu was not made");
                return;
            }
        };
        apply_theme!(&ui, &self.appearance.borrow());
        let rows: Vec<MenuRow> = items.iter().map(|item| self.menu_row(&ui, *item)).collect();
        ui.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
        let this = self.this();
        ui.on_chosen(move |at| {
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| inner.choose(at));
            }
        });
        let this = self.this();
        ui.on_step(move |by| {
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| inner.menu_step(by));
            }
        });
        let this = self.this();
        ui.on_key(move |event| {
            let mut used = false;
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| used = inner.menu_key(&event.text));
            }
            used
        });
        self.show_popup(Popup::Menu { ui, items }, x, above);
    }

    pub(super) fn open_more(&self, x: f32) {
        let items = vec![
            Item::New,
            Item::NewChecklist,
            Item::TextSize,
            Item::CopyAll,
            Item::AllNotes,
            Item::Settings,
            Item::Delete,
        ];
        self.open_menu(items, x, false);
    }

    pub(super) fn open_overflow(&self, x: f32, shown: usize) {
        let items = (shown..FORMATS.len()).map(Item::Format).collect();
        self.open_menu(items, x, true);
    }

    fn menu_state(&self) -> Option<(MenuWindowUi, Vec<Item>)> {
        match self.popup.borrow().as_ref()? {
            Popup::Menu { ui, items } => Some((ui.clone_strong(), items.clone())),
            Popup::Picker(_) => None,
        }
    }

    fn choose(&self, at: i32) {
        let Some((_, items)) = self.menu_state() else {
            return;
        };
        let Some(item) = usize::try_from(at).ok().and_then(|at| items.get(at)) else {
            return;
        };
        match *item {
            Item::New => self.outbox.send(NoteEvent::New),
            Item::NewChecklist => self.outbox.send(NoteEvent::NewChecklist),
            Item::TextSize => return,
            Item::CopyAll => self.outbox.send(NoteEvent::CopyAll),
            Item::AllNotes => self.outbox.send(NoteEvent::AllNotes),
            Item::Settings => self.outbox.send(NoteEvent::Settings),
            Item::Delete => self.outbox.send(NoteEvent::Delete),
            Item::Format(at) => self.click_format(FORMATS[at.min(FORMATS.len() - 1)].0),
        }
        self.leave_popup();
    }

    /// Smaller or larger text; the menu stays.
    fn menu_step(&self, by: i32) {
        self.step_text_size(by);
        let Some((ui, items)) = self.menu_state() else {
            return;
        };
        let rows = ui.get_rows();
        for (at, item) in items.iter().enumerate() {
            if *item == Item::TextSize && at < rows.row_count() {
                rows.set_row_data(at, self.menu_row(&ui, *item));
            }
        }
    }

    fn menu_key(&self, text: &str) -> bool {
        let Some((ui, items)) = self.menu_state() else {
            return false;
        };
        let count = items.len() as i32;
        let current = ui.get_current();
        let on_size =
            usize::try_from(current).ok().and_then(|at| items.get(at)) == Some(&Item::TextSize);
        if is(text, Key::DownArrow) || is(text, Key::Tab) {
            ui.set_current((current + 1) % count.max(1));
        } else if is(text, Key::UpArrow) || is(text, Key::Backtab) {
            ui.set_current((current + count - 1) % count.max(1));
        } else if on_size && (is(text, Key::LeftArrow) || text == "-") {
            self.menu_step(-1);
        } else if on_size && (is(text, Key::RightArrow) || text == "+") {
            self.menu_step(1);
        } else if is(text, Key::Return) || text == " " {
            self.choose(current);
        } else if is(text, Key::Escape) {
            self.leave_popup();
        } else {
            return false;
        }
        true
    }

    pub(super) fn chosen_color(&self) -> NoteColor {
        let shown = self.ui.get_note_color();
        NoteColor::ALL
            .into_iter()
            .find(|color| ui_color(*color) == shown)
            .unwrap_or_default()
    }
}
