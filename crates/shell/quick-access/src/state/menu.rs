//! The menus: of a pin, a folder, a line, Add and More.

use tt_core::quick_access::{BoardSlot, Color, ItemRef};

use super::{Sel, State, Tab};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cmd {
    Open,
    NewWindow,
    GroupWith(ItemRef),
    Rename(ItemRef),
    Locate(ItemRef),
    MoveMenu(ItemRef),
    MoveTo(ItemRef, usize),
    MoveOut(ItemRef),
    Remove(ItemRef),
    RenameGroup(usize),
    Colors(usize),
    Color(usize, Color),
    Ungroup(usize),
    Delete(usize),
    /// Said in place of Ungroup and Delete.
    Nothing,
    Pin(String),
    Show(String),
    Forget(String),
    AllApps,
    File,
    Folder,
    ToolAction,
    Import,
    GoTo(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct MenuEntry {
    pub cmd: Cmd,
    pub label: String,
    pub id: String,
    pub enabled: bool,
    pub checked: bool,
    pub color: Option<Color>,
}

fn entry(cmd: Cmd, label: impl Into<String>, id: impl Into<String>) -> MenuEntry {
    MenuEntry {
        cmd,
        label: label.into(),
        id: id.into(),
        enabled: true,
        checked: false,
        color: None,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Menu {
    pub entries: Vec<MenuEntry>,
    pub selected: usize,
    /// Where it was asked for, in popup coordinates.
    pub x: f32,
    pub y: f32,
}

impl State {
    pub(crate) fn show_menu(&mut self, entries: Vec<MenuEntry>, x: f32, y: f32) {
        self.rename = None;
        self.menu = (!entries.is_empty()).then(|| Menu {
            selected: entries.iter().position(|e| e.enabled).unwrap_or(0),
            entries,
            x,
            y,
        });
    }

    pub(crate) fn step_menu(&mut self, down: bool) {
        let Some(menu) = &mut self.menu else {
            return;
        };
        let count = menu.entries.len();
        let mut at = menu.selected;
        for _ in 0..count {
            at = if down {
                (at + 1) % count
            } else {
                (at + count - 1) % count
            };
            if menu.entries[at].enabled {
                menu.selected = at;
                return;
            }
        }
    }

    /// The menu of what is selected.
    pub(crate) fn menu_of(&self, sel: &Sel) -> Vec<MenuEntry> {
        match sel {
            Sel::Slot(BoardSlot::Pin(at)) => self.pin_menu(*at),
            Sel::Slot(BoardSlot::Folder(g)) => self.folder_menu(*g),
            Sel::App(id) => self.app_menu(id),
        }
    }

    fn pin_menu(&self, at: ItemRef) -> Vec<MenuEntry> {
        let Some(item) = self.item(at) else {
            return Vec::new();
        };
        let mut menu = vec![entry(Cmd::Open, "Open", "qa-menu-open")];
        let target = self.shell_target(&item.target);
        if target
            .as_ref()
            .is_some_and(|t| self.running.contains_key(t))
        {
            menu.push(entry(Cmd::NewWindow, "New window", "qa-menu-new-window"));
        }
        let loose = self.board().is_loose(at.group);
        if loose {
            if self.board().tile_count() > 1 {
                menu.push(entry(Cmd::GroupWith(at), "Group with…", "qa-menu-group"));
            }
            if self.board().groups.len() > 1 {
                menu.push(entry(Cmd::MoveMenu(at), "Move to…", "qa-menu-move"));
            }
        } else {
            let id = format!("qa-remove-from-group-{}-{}", at.group, at.item);
            menu.push(entry(Cmd::MoveOut(at), "Move out of group", id));
        }
        menu.push(entry(Cmd::Rename(at), "Rename", "qa-menu-rename"));
        if target.as_ref().is_some_and(|t| self.missing.contains(t)) {
            menu.push(entry(Cmd::Locate(at), "Locate", "qa-menu-locate"));
        }
        menu.push(entry(Cmd::Remove(at), "Remove pin", "qa-menu-remove"));
        menu
    }

    pub(crate) fn move_menu(&self, at: ItemRef) -> Vec<MenuEntry> {
        let groups = self.board().groups.iter().enumerate();
        groups
            .filter(|(g, _)| *g != at.group && !self.board().is_loose(*g))
            .map(|(g, group)| {
                entry(
                    Cmd::MoveTo(at, g),
                    group.name.clone(),
                    format!("qa-menu-move-{g}"),
                )
            })
            .collect()
    }

    pub(crate) fn folder_menu(&self, g: usize) -> Vec<MenuEntry> {
        let Some(group) = self.board().groups.get(g) else {
            return Vec::new();
        };
        let mut menu = vec![
            entry(Cmd::Open, "Open", "qa-menu-open"),
            entry(Cmd::RenameGroup(g), "Rename", "qa-menu-rename"),
            entry(Cmd::Colors(g), "Group colour", "qa-menu-color"),
        ];
        if self.open == Some(g) {
            menu.remove(0);
        }
        let pins = group.items.len();
        let noun = if pins == 1 { "pin" } else { "pins" };
        let ungroup = format!("Ungroup · keep {pins} {noun}");
        menu.push(entry(Cmd::Ungroup(g), ungroup, format!("qa-ungroup-{g}")));
        menu.push(entry(Cmd::Delete(g), "Delete group…", "qa-menu-delete"));
        if group.has_unknown_data() {
            for line in menu.iter_mut().rev().take(2) {
                line.enabled = false;
            }
            let mut why = entry(Cmd::Nothing, super::text::GROUP_UNKNOWN_DATA, "qa-menu-why");
            why.enabled = false;
            menu.push(why);
        }
        menu
    }

    pub(crate) fn color_menu(&self, g: usize) -> Vec<MenuEntry> {
        let now = self.board().groups.get(g).map(|group| group.color);
        Color::ALL
            .iter()
            .map(|color| {
                let id = format!("qa-menu-color-{}", color.id());
                let mut line = entry(Cmd::Color(g, *color), color.label(), id);
                line.color = Some(*color);
                line.checked = now == Some(*color);
                line
            })
            .collect()
    }

    fn app_menu(&self, id: &str) -> Vec<MenuEntry> {
        let mut menu = vec![entry(Cmd::Open, "Open", "qa-menu-open")];
        menu.push(if self.pin_of(id).is_some() {
            entry(Cmd::Show(id.to_owned()), "Show in Pinned", "qa-menu-show")
        } else {
            entry(Cmd::Pin(id.to_owned()), "Pin to Pinned", "qa-menu-pin")
        });
        if self.tab == Tab::Recent && !self.filtering() {
            let saved = self
                .launches
                .iter()
                .any(|launch| launch.app_id.eq_ignore_ascii_case(id));
            if saved {
                let forget = Cmd::Forget(id.to_owned());
                menu.push(entry(forget, "Remove from Recent", "qa-menu-forget"));
            }
        }
        menu
    }

    pub(crate) fn add_entries() -> Vec<MenuEntry> {
        vec![
            entry(Cmd::AllApps, "All apps", "qa-menu-all"),
            entry(Cmd::File, "File…", "qa-menu-file"),
            entry(Cmd::Folder, "Folder…", "qa-menu-folder"),
            entry(Cmd::ToolAction, "Tool action…", "qa-menu-tool"),
            entry(Cmd::Import, "Import from Start", "qa-import"),
        ]
    }

    pub(crate) fn more_entries(&self) -> Vec<MenuEntry> {
        let mut menu = vec![entry(Cmd::Import, "Import from Start", "qa-import")];
        for slot in self.board().slots() {
            if let BoardSlot::Folder(g) = slot {
                let group = &self.board().groups[g];
                let label = format!("Go to {} · {}", group.name, group.items.len());
                menu.push(entry(Cmd::GoTo(g), label, format!("qa-menu-goto-{g}")));
            }
        }
        menu
    }
}
