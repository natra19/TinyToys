//! Menus and what their lines do, names being edited, and the confirmations.

use slint::platform::Key;
use tt_core::quick_access::{BoardSlot, ItemRef, text};

use super::{Close, Session};
use crate::state::{Card, Cmd, Naming, Sel, State, Subject, Tab};
use crate::ui::Place;
use crate::view::Scrolls;

fn is(text: &str, key: Key) -> bool {
    text == slint::SharedString::from(key).as_str()
}

impl Session {
    fn open_menu(
        &self,
        entries: impl FnOnce(&State) -> Vec<crate::state::MenuEntry>,
        x: f32,
        y: f32,
    ) {
        self.commit_name();
        self.change(|state| {
            let entries = entries(state);
            state.show_menu(entries, x, y);
        });
    }

    /// Right click on a tile, member or line.
    pub(super) fn context(&self, place: Place, index: i32, x: f32, y: f32) {
        let Some(sel) = self.sel_at(place, index) else {
            return;
        };
        self.change(|state| (state.selected, state.rail) = (Some(sel.clone()), None));
        self.open_menu(|state| state.menu_of(&sel), x, y);
    }

    pub(super) fn menu_of_selected(&self) {
        let sel = self
            .state
            .borrow()
            .as_ref()
            .and_then(|s| s.selected.clone());
        if let Some(sel) = sel {
            let (x, y) = self.warm.view.selected_point(&self.ui);
            self.open_menu(|state| state.menu_of(&sel), x, y);
        }
    }

    pub(super) fn add_menu(&self) {
        if self.read_only.get().is_none() {
            let x = self.ui.popup_width() - 240.0;
            self.open_menu(|_| State::add_entries(), x, 56.0);
        }
    }

    pub(super) fn more_menu(&self) {
        if self.read_only.get().is_none() {
            let x = self.ui.popup_width() - 100.0;
            self.open_menu(State::more_entries, x, 118.0);
        }
    }

    pub(super) fn folder_menu_clicked(&self) {
        let panel = self.state.borrow().as_ref().and_then(State::panel);
        if let Some((group, layout)) = panel {
            let (x, y) = (layout.panel.right() - 40.0, layout.panel.y + 46.0);
            self.open_menu(|state| state.folder_menu(group), x, y);
        }
    }

    pub(super) fn close_menu(&self) {
        self.change(|state| state.menu = None);
        self.refocus();
    }

    pub(super) fn menu_key(&self, key: &str) -> bool {
        if is(key, Key::Escape) {
            self.close_menu();
        } else if is(key, Key::UpArrow) || is(key, Key::DownArrow) {
            let down = is(key, Key::DownArrow);
            self.change(|state| state.step_menu(down));
        } else if is(key, Key::Return) || key == " " {
            let selected = self.state.borrow().as_ref().and_then(|s| {
                let menu = s.menu.as_ref()?;
                Some(menu.selected)
            });
            if let Some(selected) = selected {
                self.menu_chosen(selected);
            }
        }
        true
    }

    pub(super) fn menu_chosen(&self, index: usize) {
        let taken = self.change(|state| {
            let menu = state.menu.as_ref()?;
            let line = menu.entries.get(index).filter(|line| line.enabled)?;
            let taken = (line.cmd.clone(), menu.x, menu.y);
            state.menu = None;
            Some(taken)
        });
        let Some(Some((cmd, x, y))) = taken else {
            return;
        };
        match cmd {
            Cmd::MoveMenu(at) => self.open_menu(|state| state.move_menu(at), x, y),
            Cmd::Colors(g) => self.open_menu(|state| state.color_menu(g), x, y),
            cmd => self.run_command(cmd),
        }
    }

    pub(super) fn run_command(&self, cmd: Cmd) {
        let writable = self.read_only.get().is_none();
        match cmd {
            Cmd::Open => {
                let sel = self
                    .state
                    .borrow()
                    .as_ref()
                    .and_then(|s| s.selected.clone());
                match sel {
                    Some(Sel::Slot(BoardSlot::Folder(g))) => self.open_folder(g),
                    _ => self.open_selected(false),
                }
            }
            Cmd::NewWindow => self.open_selected(true),
            Cmd::AllApps => self.show_view(Tab::All),
            Cmd::Show(id) => {
                let at = self.state.borrow().as_ref().and_then(|s| s.pin_of(&id));
                if let Some(at) = at {
                    self.reveal_pin(at);
                }
            }
            Cmd::GoTo(g) => {
                self.show_view(Tab::Pinned);
                self.open_folder(g);
            }
            Cmd::Forget(id) => self.forget_recent(Some(&id)),
            Cmd::Color(..) | Cmd::Ungroup(_) | Cmd::Delete(_) | Cmd::Pin(_) if !writable => {}
            Cmd::Color(g, color) => self.edit_board(|state| {
                state.editor.set_color(g, color);
                Some(String::new())
            }),
            Cmd::Ungroup(g) => self.edit_board(|state| {
                let message = state.editor.ungroup_folder(g).ok()?;
                state.open = None;
                state.selected = None;
                Some(message)
            }),
            Cmd::Delete(g) => {
                let locked = self.state.borrow().as_ref().is_none_or(|s| {
                    s.board()
                        .groups
                        .get(g)
                        .is_none_or(|group| group.has_unknown_data())
                });
                if locked {
                    self.say(text::GROUP_UNKNOWN_DATA);
                } else {
                    self.change(|state| state.card = Some(Card::DeleteFolder { group: g }));
                }
            }
            Cmd::Pin(id) => self.edit_board(|state| state.pin_app(&id)),
            _ if !writable => {}
            Cmd::GroupWith(at) => {
                self.change(|state| {
                    state.open = None;
                    state.pairing = Some(at);
                    state.selected = Some(Sel::pin(at));
                });
                self.say(text::GROUP_PARTNER_PROMPT);
                self.ui.invoke_focus_board();
            }
            Cmd::Rename(at) => self.start_rename(Subject::Item(at)),
            Cmd::RenameGroup(g) => self.start_rename(Subject::Group(g)),
            Cmd::Locate(at) => self.locate(at),
            Cmd::MoveTo(at, g) => self.edit_board(|state| state.add_to(at, g)),
            Cmd::MoveOut(at) => self.edit_board(|state| state.move_out(at, None)),
            Cmd::Remove(at) => self.remove_pin(at),
            Cmd::File | Cmd::Folder => {
                let folder = cmd == Cmd::Folder;
                let group = self.state.borrow().as_ref().and_then(|s| s.open);
                self.ask_path(folder, move |session, path| {
                    let item = session.path_item(folder, &path);
                    session.add(group, item);
                });
            }
            Cmd::ToolAction => {
                let group = self.state.borrow().as_ref().and_then(|s| s.open);
                self.open_picker(group, None);
            }
            Cmd::Import => self.import(),
            Cmd::MoveMenu(_) | Cmd::Colors(_) | Cmd::Nothing => {}
        }
    }

    pub(super) fn open_folder(&self, group: usize) {
        self.commit_name();
        self.change(|state| state.open_folder(group));
        self.ui.set_folder_scroll(0.0);
        self.ui.invoke_focus_board();
        self.check_targets();
    }

    pub(super) fn remove_pin(&self, at: ItemRef) {
        self.edit_board(|state| {
            state.card = None;
            state.editor.remove_pin(at)
        });
    }

    pub(super) fn delete_folder(&self, group: usize) {
        self.edit_board(|state| {
            state.card = None;
            let message = state.editor.delete_folder(group).ok()?;
            state.open = None;
            state.selected = None;
            Some(message)
        });
    }

    pub(super) fn start_rename(&self, subject: Subject) {
        if self.read_only.get().is_some() {
            return;
        }
        self.commit_name();
        self.change(|state| {
            state.menu = None;
            state.rename = Some(Naming {
                subject,
                initial: false,
            });
        });
    }

    /// Enter, the focus leaving, or a click elsewhere. A new folder's name is part of the
    /// step that made it; any other name is a step of its own.
    pub(super) fn commit_name(&self) {
        let naming = self.change_quietly(|state| state.rename.take());
        let Some(Some(naming)) = naming else {
            return;
        };
        let name = self.ui.name_text();
        self.edit_board(|state| {
            match naming.subject {
                Subject::Item(at) => state.editor.rename_item(at, &name),
                Subject::Group(g) if naming.initial => {
                    state.editor.rename_group_initial(g, &name);
                }
                Subject::Group(g) => state.editor.rename_group(g, &name),
            }
            // a new folder is already a change of its own
            naming.initial.then(|| text::group_created().to_owned())
        });
        if naming.initial {
            self.save();
        }
    }

    /// Esc keeps the old name, and a folder just made stays.
    pub(super) fn cancel_name(&self) {
        self.change(|state| state.rename = None);
        self.refocus();
    }

    pub(super) fn confirmed(&self, card: &Card) -> bool {
        match card {
            Card::DeleteFolder { group } => self.delete_folder(*group),
            Card::ClearRecent => {
                self.close_card();
                self.forget_recent(None);
            }
            Card::TurnOffRecent => {
                self.close_card();
                self.turn_recent(false);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn close_popup_keeping(&self) {
        self.close(Close::Keep);
    }
}
