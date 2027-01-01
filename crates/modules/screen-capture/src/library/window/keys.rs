//! The keyboard: the cursor that moves in the grid, and what each key does.

use slint::SharedString;
use slint::platform::Key as Named;

use super::{Inner, Request};
use crate::library::layout::Move;

impl Inner {
    pub(super) fn reveal_cursor(&self) {
        let scroll = self.scroll();
        let view = self.ui.get_grid_height();
        let to = {
            let state = self.state.borrow();
            let index = state.cursor.as_deref().and_then(|c| state.index_of(c));
            index.map(|index| state.layout.reveal(index, scroll, view))
        };
        if let Some(to) = to
            && to != scroll
        {
            self.ui.set_scroll_y(-to);
        }
    }

    fn move_cursor(&self, to: Move, extend: bool) {
        let view = self.ui.get_grid_height();
        {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            if state.shown.is_empty() {
                return;
            }
            let from = state.cursor.as_deref().and_then(|c| state.index_of(c));
            // with no cursor yet, `End` still goes to the end
            let next = match from {
                Some(from) => state.layout.step(from, to, view),
                None if to == Move::End => state.layout.step(0, to, view),
                None => 0,
            };
            let before = state.cursor.clone();
            let Some(path) = state.at(next).map(|item| item.path.clone()) else {
                return;
            };
            state.cursor = Some(path.clone());
            if extend {
                let mut selection = std::mem::take(&mut state.selection);
                selection.range(&state.order(), &path, before.as_deref());
                state.selection = selection;
            }
        }
        self.reveal_cursor();
        self.paint();
    }

    /// The menu of the tile with the cursor, at the middle of its picture.
    fn keyboard_menu(&self) {
        let cursor = self.state.borrow().cursor.clone();
        let Some(path) = cursor else {
            return;
        };
        let Some(index) = self.state.borrow().index_of(&path) else {
            return;
        };
        self.reveal_cursor();
        let scroll = self.scroll();
        let at = {
            let state = self.state.borrow();
            let layout = &state.layout;
            layout.row_of(index).map(|row| {
                let column = match row.kind {
                    crate::library::layout::RowKind::Tiles { start, .. } => index - start,
                    crate::library::layout::RowKind::Heading(_) => 0,
                };
                (
                    layout.x(column) + layout.tile_width / 2.0,
                    row.top - scroll + layout.plate_height / 2.0,
                )
            })
        };
        if let Some((x, y)) = at {
            let left = self.ui.get_grid_left() + 16.0;
            self.open_menu(index as i32, (left + x, self.ui.get_grid_top() + y));
        }
    }

    /// A key on the grid, or one the focused control did not use. Whether it was used.
    pub(crate) fn key(&self, text: &str, control: bool, shift: bool) -> bool {
        let is = |key: Named| SharedString::from(key) == text;
        // Ctrl with a letter may arrive as its control code.
        let letter = |wanted: char| {
            let code = (wanted as u8 - b'a' + 1) as char;
            control
                && text
                    .chars()
                    .next()
                    .is_some_and(|c| c.to_ascii_lowercase() == wanted || c == code)
        };
        if is(Named::Escape) {
            self.escape();
        } else if letter('f') {
            self.ui.invoke_focus_search();
        } else if letter('a') {
            {
                let mut state = self.state.borrow_mut();
                let state = &mut *state;
                let mut selection = std::mem::take(&mut state.selection);
                selection.all(&state.order());
                state.selection = selection;
            }
            self.paint();
        } else if letter('c') {
            let targets = self.state.borrow().targets();
            self.copy(targets);
        } else if is(Named::Delete) {
            self.delete();
        } else if is(Named::F2) {
            let targets = self.state.borrow().targets();
            if let [path] = targets.as_slice() {
                self.start_rename(path);
            }
        } else if is(Named::Menu) || (shift && is(Named::F10)) {
            self.keyboard_menu();
        } else if is(Named::Return) {
            let cursor = self.state.borrow().cursor.clone();
            if let Some(path) = cursor {
                self.open_item(&path);
            }
        } else if text == " " {
            let cursor = self.state.borrow().cursor.clone();
            if let Some(path) = cursor {
                self.state.borrow_mut().selection.toggle(&path);
                self.paint();
            }
        } else {
            let to = [
                (Named::LeftArrow, Move::Left),
                (Named::RightArrow, Move::Right),
                (Named::UpArrow, Move::Up),
                (Named::DownArrow, Move::Down),
                (Named::Home, Move::Home),
                (Named::End, Move::End),
                (Named::PageUp, Move::PageUp),
                (Named::PageDown, Move::PageDown),
            ]
            .into_iter()
            .find(|(key, _)| SharedString::from(*key) == text);
            let Some((_, to)) = to else {
                return false;
            };
            self.move_cursor(to, shift);
        }
        true
    }

    /// Clears the selection, then the search, then closes.
    fn escape(&self) {
        let (renaming, selected, searching) = {
            let state = self.state.borrow();
            (
                state.renaming.is_some(),
                !state.selection.is_empty(),
                !state.query.is_empty(),
            )
        };
        if renaming {
            self.end_rename();
        } else if selected {
            self.clear_selection();
        } else if searching {
            self.search("");
            self.ui.invoke_focus_grid();
        } else {
            self.send(Request::Closed);
        }
    }
}
