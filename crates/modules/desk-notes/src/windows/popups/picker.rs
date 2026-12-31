//! The colour picker: six named swatches in two rows of three.

use slint::ComponentHandle;
use slint::platform::Key;
use tt_core::notes::NoteColor;
use tt_ui::{ToolWindow, apply_theme, create_tool_window};

use super::{Popup, is};
use crate::windows::note::{Inner, ui_color};
use crate::windows::ui::{PickerWindowUi, Tokens};

const COLUMNS: i32 = 3;

impl Inner {
    pub(in crate::windows) fn open_picker(&self, x: f32) {
        let ui = match create_tool_window(ToolWindow::Active, PickerWindowUi::new) {
            Ok(ui) => ui,
            Err(error) => {
                tracing::warn!(%error, "the colour picker was not made");
                return;
            }
        };
        apply_theme!(&ui, &self.appearance.borrow());
        let color = self.chosen_color();
        ui.set_chosen_color(ui_color(color));
        let at = NoteColor::ALL.iter().position(|c| *c == color).unwrap_or(0);
        ui.set_current(at as i32);
        let this = self.this();
        ui.on_chosen(move |at| {
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| inner.pick(at));
            }
        });
        let this = self.this();
        ui.on_key(move |event| {
            let mut used = false;
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| used = inner.picker_key(&event.text));
            }
            used
        });
        self.show_popup(Popup::Picker(ui), x - 100.0, false);
    }

    fn pick(&self, at: i32) {
        if let Some(color) = usize::try_from(at)
            .ok()
            .and_then(|at| NoteColor::ALL.get(at))
        {
            self.choose_color(*color);
            self.leave_popup();
        }
    }

    fn picker_key(&self, text: &str) -> bool {
        let ui = match self.popup.borrow().as_ref() {
            Some(Popup::Picker(ui)) => ui.clone_strong(),
            _ => return false,
        };
        let count = NoteColor::ALL.len() as i32;
        let current = ui.get_current();
        let step = if is(text, Key::RightArrow) || is(text, Key::Tab) {
            1
        } else if is(text, Key::LeftArrow) || is(text, Key::Backtab) {
            count - 1
        } else if is(text, Key::DownArrow) || is(text, Key::UpArrow) {
            COLUMNS
        } else if is(text, Key::Return) || text == " " {
            self.pick(current);
            return true;
        } else if is(text, Key::Escape) {
            self.leave_popup();
            return true;
        } else {
            return false;
        };
        ui.set_current((current + step) % count);
        true
    }
}
