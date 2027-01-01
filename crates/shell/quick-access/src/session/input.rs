//! The callbacks of the window: keys, typing and clicks.

use slint::platform::Key;
use tt_core::quick_access::{BoardSlot, Direction, ItemRef};

use super::{Close, Session};
use crate::state::{Card, Cmd, Sel, State, Subject, Tab};
use crate::ui::Place;
use crate::view::Scrolls;

mod wire;

fn is(text: &str, key: Key) -> bool {
    text == slint::SharedString::from(key).as_str()
}

/// Text a key writes; Slint's names for other keys are control or private-use characters.
fn printable(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c))
}

fn direction(text: &str) -> Option<Direction> {
    let directions = [
        (Key::LeftArrow, Direction::Left),
        (Key::RightArrow, Direction::Right),
        (Key::UpArrow, Direction::Up),
        (Key::DownArrow, Direction::Down),
    ];
    let found = directions.into_iter().find(|(key, _)| is(text, *key));
    found.map(|(_, direction)| direction)
}

impl Session {
    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> Option<T> {
        self.state.borrow().as_ref().map(read)
    }

    fn typed(&self, text: &str) {
        self.commit_name();
        self.change(|state| state.set_query(text));
        if !text.trim().is_empty() {
            self.read_directory();
        }
    }

    fn filter_key(&self, text: &str, ctrl: bool) -> bool {
        if is(text, Key::Return) {
            self.open_selected(ctrl);
        } else if is(text, Key::DownArrow) {
            self.ui.invoke_focus_board();
        } else {
            return false;
        }
        true
    }

    fn board_key(&self, text: &str, ctrl: bool) -> bool {
        if let Some(direction) = direction(text) {
            let to_filter = self.change(|state| state.step(direction));
            if to_filter == Some(true) {
                self.ui.invoke_focus_filter();
            }
        } else if is(text, Key::Return) {
            self.open_selected(ctrl);
        } else if is(text, Key::Delete) {
            self.delete_selected();
        } else {
            return false;
        }
        true
    }

    /// Keys taken before the focused control sees them: menus, the partner of a group, and
    /// the shortcuts of the spec.
    fn shortcut(&self, text: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        let Some((layer, menu, naming, pairing, empty)) = self.read(|s| {
            (
                s.card.is_some() || s.picker.is_some(),
                s.menu.is_some(),
                s.rename.is_some(),
                s.pairing.is_some(),
                s.query.is_empty(),
            )
        }) else {
            return false;
        };
        if layer || naming {
            return false;
        }
        if menu {
            return self.menu_key(text);
        }
        if pairing && is(text, Key::Return) {
            self.group_with_selected();
            return true;
        }
        if pairing && let Some(direction) = direction(text) {
            self.change(|state| state.step(direction));
            return true;
        }
        let letter = text.to_lowercase();
        if alt && !ctrl {
            return self.alt_key(&letter);
        }
        if ctrl && !alt {
            if let Some(direction) = direction(text) {
                return empty && self.nudge(direction);
            }
            match letter.as_str() {
                "f" => self.ui.invoke_focus_filter(),
                "g" => self.start_pairing(),
                "j" => self.more_menu(),
                "o" => self.run_command(if shift { Cmd::Folder } else { Cmd::File }),
                "p" => self.pin_selected(),
                "z" if empty => self.undo(),
                _ => return false,
            }
            return true;
        }
        if is(text, Key::F2) {
            self.rename_selected(shift);
        } else if is(text, Key::Menu) || (shift && is(text, Key::F10)) {
            self.menu_of_selected();
        } else {
            return false;
        }
        true
    }

    fn alt_key(&self, letter: &str) -> bool {
        let tab = match letter {
            "1" => Tab::Pinned,
            "2" => Tab::All,
            "3" => Tab::Recent,
            _ => {
                let shown = self.read(|s| s.tab == Tab::All && !s.filtering());
                let mut chars = letter.chars();
                let (Some(first), None) = (chars.next(), chars.next()) else {
                    return false;
                };
                let jumped = shown == Some(true) && (first.is_alphabetic() || first == '#');
                if jumped {
                    self.jump_to(first.to_uppercase().next().unwrap_or(first));
                }
                return jumped;
            }
        };
        self.show_view(tab);
        true
    }

    /// Keys the focused control did not use: Esc, and typing that belongs to the filter.
    fn other_key(&self, text: &str, ctrl: bool, other: bool) -> bool {
        if is(text, Key::Escape) {
            self.escape();
            return true;
        }
        let erase = is(text, Key::Backspace);
        if ctrl || other || !(erase || printable(text)) {
            return false;
        }
        let Some(layer) = self.read(|s| s.picker.is_some() || s.card.is_some() || s.menu.is_some())
        else {
            // Buffer keys typed on a cold open before the layout finishes loading.
            let mut pending = self.pending_keys.borrow_mut();
            if erase {
                pending.pop();
            } else {
                pending.push_str(text);
            }
            return true;
        };
        if layer {
            return false;
        }
        let Some(mut query) = self.read(|state| state.query.clone()) else {
            return false;
        };
        if erase {
            query.pop();
        } else {
            query.push_str(text);
        }
        self.set_filter(&query);
        self.ui.invoke_focus_filter();
        true
    }

    fn set_filter(&self, query: &str) {
        self.ui.invoke_set_filter(query.into());
        self.typed(query);
    }

    /// One layer per press.
    pub(super) fn escape(&self) {
        let Some(state) = self.read(|s| {
            (
                s.dragging(),
                s.pairing.is_some(),
                s.rename.is_some(),
                s.menu.is_some(),
                s.card.is_some(),
                s.picker.is_some(),
                s.open.is_some(),
                !s.query.is_empty(),
                s.tab != Tab::Pinned,
            )
        }) else {
            return self.close(Close::Restore);
        };
        match state {
            (true, ..) => {
                self.change(State::cancel_drag);
            }
            (_, true, ..) => {
                self.change(|state| state.pairing = None);
                self.say("");
            }
            (_, _, true, ..) => self.cancel_name(),
            (_, _, _, true, ..) => self.close_menu(),
            (_, _, _, _, true, ..) => self.close_card(),
            (_, _, _, _, _, true, ..) => self.close_picker(),
            (_, _, _, _, _, _, true, ..) => self.close_folder(),
            (_, _, _, _, _, _, _, true, _) => {
                self.set_filter("");
                self.ui.invoke_focus_filter();
            }
            (_, _, _, _, _, _, _, _, true) => self.show_view(Tab::Pinned),
            _ => self.close(Close::Restore),
        }
    }

    pub(super) fn show_view(&self, tab: Tab) {
        self.commit_name();
        self.ui.invoke_set_filter("".into());
        self.change(|state| state.set_tab(tab));
        self.ui.set_list_scroll(0.0);
        match tab {
            Tab::Pinned => {}
            Tab::All => self.read_directory(),
            Tab::Recent => self.read_recent(),
        }
        self.ui.invoke_focus_filter();
    }

    fn view_chosen(&self, index: i32) {
        let tab = match index {
            1 => Tab::All,
            2 => Tab::Recent,
            _ => Tab::Pinned,
        };
        self.show_view(tab);
    }

    /// A click on an entry of the rail.
    fn rail_clicked(&self, index: i32) {
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        self.change(|state| {
            if index < state.rail_entries().len() {
                (state.selected, state.rail) = (None, Some(index));
            }
        });
        self.open_selected(false);
    }

    /// What the tile, member or line at `index` is.
    pub(super) fn sel_at(&self, place: Place, index: i32) -> Option<Sel> {
        let index = usize::try_from(index).ok()?;
        self.read(|state| match place {
            Place::Board => state.board().slots().get(index).copied().map(Sel::Slot),
            Place::Folder => {
                let group = state.panel_group()?;
                Some(Sel::pin(ItemRef::new(group, index)))
            }
            Place::List => state.rows().get(index)?.sel(),
        })?
    }

    /// A click or the accessible action.
    pub(super) fn clicked(&self, place: Place, index: i32, ctrl: bool) {
        self.commit_name();
        let Some(sel) = self.sel_at(place, index) else {
            return;
        };
        self.change(|state| (state.selected, state.rail) = (Some(sel), None));
        if self.read(|s| s.pairing.is_some()) == Some(true) {
            self.group_with_selected();
        } else {
            self.open_selected(ctrl);
        }
    }

    /// The pin mark of a line: pins, or shows where it is pinned.
    fn pin_clicked(&self, row: i32) {
        match self.sel_at(Place::List, row) {
            Some(Sel::App(id)) => {
                if self.read(|s| s.pin_of(&id).is_some()) == Some(true) {
                    self.run_command(Cmd::Show(id));
                } else {
                    self.run_command(Cmd::Pin(id));
                }
            }
            Some(Sel::Slot(BoardSlot::Pin(at))) => self.reveal_pin(at),
            _ => {}
        }
    }

    fn pin_selected(&self) {
        match self.read(|s| s.selected.clone()).flatten() {
            Some(Sel::App(id)) => {
                let pinned = self.read(|s| s.pin_of(&id).is_some()) == Some(true);
                self.run_command(if pinned { Cmd::Show(id) } else { Cmd::Pin(id) });
            }
            Some(Sel::Slot(BoardSlot::Pin(at))) => self.reveal_pin(at),
            _ => {}
        }
    }

    /// Shows a pin in the Pinned view, opening its folder.
    pub(super) fn reveal_pin(&self, at: ItemRef) {
        self.show_view(Tab::Pinned);
        self.change(|state| {
            if !state.board().is_loose(at.group) {
                state.open_folder(at.group);
            }
            state.selected = Some(Sel::pin(at));
        });
        self.ui.invoke_focus_board();
    }

    fn rename_selected(&self, folder: bool) {
        let sel = self.read(|s| s.selected.clone()).flatten();
        match sel {
            Some(Sel::Slot(BoardSlot::Folder(g))) => self.start_rename(Subject::Group(g)),
            Some(Sel::Slot(BoardSlot::Pin(at))) => {
                let loose = self.read(|s| s.board().is_loose(at.group)) == Some(true);
                if !folder {
                    self.start_rename(Subject::Item(at));
                } else if !loose {
                    self.start_rename(Subject::Group(at.group));
                }
            }
            _ => {}
        }
    }

    fn delete_selected(&self) {
        match self.read(|s| (s.selected.clone(), s.listing())) {
            Some((Some(Sel::Slot(BoardSlot::Folder(g))), false)) => {
                self.run_command(Cmd::Delete(g));
            }
            Some((Some(Sel::Slot(BoardSlot::Pin(at))), _)) => self.run_command(Cmd::Remove(at)),
            _ => {}
        }
    }

    fn nudge(&self, direction: Direction) -> bool {
        if self.read_only.get().is_some() || self.read(State::listing) != Some(false) {
            return false;
        }
        if self.change(|state| state.nudge(direction)) == Some(true) {
            self.edited(None);
            self.ui.invoke_focus_board();
        }
        true
    }

    fn start_pairing(&self) {
        let pin = self.read(|s| {
            let at = s.selected_pin()?;
            (!s.listing() && s.board().is_loose(at.group)).then_some(at)
        });
        let Some(Some(at)) = pin else {
            return;
        };
        if self.read_only.get().is_some() {
            return;
        }
        self.change(|state| state.pairing = Some(at));
        self.say(tt_core::quick_access::text::GROUP_PARTNER_PROMPT);
        self.ui.invoke_focus_board();
    }

    /// Enter or a click on the partner.
    fn group_with_selected(&self) {
        let chosen = self
            .read(|s| Some((s.pairing?, s.selected.clone()?)))
            .flatten();
        let Some((source, target)) = chosen else {
            return;
        };
        if target == Sel::pin(source) {
            return;
        }
        self.change(|state| state.pairing = None);
        self.edit_board(|state| {
            let slot = state
                .board()
                .slots()
                .iter()
                .position(|s| Sel::Slot(*s) == target)?;
            match state.board().slots()[slot] {
                BoardSlot::Pin(_) => state.group_into(slot, source),
                BoardSlot::Folder(g) => state.add_to(source, g),
            }
        });
    }

    pub(super) fn close_folder(&self) {
        self.commit_name();
        self.change(State::close_folder);
        self.ui.invoke_focus_filter();
    }

    fn folder_add(&self) {
        if let Some(Some(group)) = self.read(|s| s.open) {
            self.open_picker(Some(group), None);
        }
    }

    fn folder_rename(&self) {
        if let Some(Some(group)) = self.read(|s| s.open) {
            self.start_rename(Subject::Group(group));
        }
    }

    fn invite_clicked(&self) {
        if self.read_only.get().is_none() {
            self.open_picker(None, None);
        }
    }

    /// The button under an empty view: turn Recent on, or read the apps again.
    fn empty_clicked(&self) {
        if self.read(|s| s.tab == Tab::Recent && !s.recent_on && !s.filtering()) == Some(true) {
            self.turn_recent(true);
        } else {
            self.reread_directory();
        }
    }

    fn recent_clear_asked(&self) {
        self.change(|state| state.card = Some(Card::ClearRecent));
    }

    fn recent_off_asked(&self) {
        self.change(|state| state.card = Some(Card::TurnOffRecent));
    }

    fn open_settings(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        self.close(Close::Keep);
        inner.host.open_settings();
    }

    fn open_app_window(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        self.close(Close::Keep);
        inner.host.open_app_window();
    }
}
