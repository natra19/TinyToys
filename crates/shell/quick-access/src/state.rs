//! What one opening of the popup shows: the board, the view, the filter, the selection and
//! what is known about the pinned targets. Pure: no IO, no Win32, no Slint.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use tt_core::ModuleId;
use tt_core::quick_access::text::{self, ItemState};
use tt_core::quick_access::{
    Board, BoardSlot, Direction, Directory, Editor, FolderPanelLayout, HEADER_HEIGHT, Item,
    ItemRef, Metrics, Move, RAIL_ACTIONS, RecentLaunch, Rect, Style, Target, ToolAction,
    VIEWS_HEIGHT, arrange_folder_panel, arrange_tiles, expand_path, matches_name, matching_windows,
    navigate,
};
use tt_win::shell_items::ShellTarget;

use crate::desktop::RunningWindow;
use crate::host::ToolState;

mod card;
mod drag;
mod menu;
mod picker;
mod rows;

#[cfg(test)]
mod tests;

pub(crate) use card::Card;
pub(crate) use drag::{Drag, Drop, Source};
pub(crate) use menu::{Cmd, Menu, MenuEntry};
pub(crate) use picker::{Apps, Entry, Picker};
pub(crate) use rows::Row;

/// Where the entries of the rail are, seen from the board: beside it.
const RAIL_TOP: f32 = -50.0;
const RAIL_STEP: f32 = 44.0;
/// Under the board.
const BOTTOM: f32 = 12.0;
/// The height of a line of a list.
pub(crate) const LINE: f32 = 44.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Pinned,
    All,
    Recent,
}

/// What the keyboard acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sel {
    /// A tile of the board, a member of the open folder, or a pin among the results.
    Slot(BoardSlot),
    /// An installed app, by its id.
    App(String),
}

impl Sel {
    pub(crate) fn pin(at: ItemRef) -> Self {
        Self::Slot(BoardSlot::Pin(at))
    }

    pub(crate) fn folder(group: usize) -> Self {
        Self::Slot(BoardSlot::Folder(group))
    }
}

/// What is renamed: a pin or a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    Item(ItemRef),
    Group(usize),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Naming {
    pub subject: Subject,
    /// Just created: its name is part of the step that made it.
    pub initial: bool,
}

/// The installed apps, read when All apps or a search first asks.
#[derive(Clone, Default)]
pub(crate) enum DirState {
    #[default]
    Unread,
    Reading,
    Ready(Rc<Directory>),
    Failed,
}

/// The tiles of the board, placed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tiles {
    pub tiles: Vec<(BoardSlot, Rect)>,
    pub columns: usize,
    pub height: f32,
}

/// How the tools are, asked once when the popup opens.
pub(crate) type Tools = HashMap<ModuleId, ToolState>;

pub(crate) struct State {
    pub editor: Editor,
    pub tools: Tools,
    /// The `Show TinyToys tools` setting.
    pub show_tools: bool,
    /// The pins of Start are being read.
    pub importing: bool,
    pub query: String,
    pub tab: Tab,
    /// The folder that is open over the board.
    pub open: Option<usize>,
    pub selected: Option<Sel>,
    /// The entry of the rail that is selected, in place of an item.
    pub rail: Option<usize>,
    /// The room for the board when the work area is narrower than its grid.
    pub width: Option<f32>,
    /// The popup's height, fixed at open.
    pub height: f32,
    /// The values of the `%VAR%` prefixes, by upper-case name.
    folders: HashMap<String, String>,
    pub missing: HashSet<ShellTarget>,
    pub running: HashMap<ShellTarget, Vec<RunningWindow>>,
    /// The open windows, in Windows' own order, read when a view asks.
    pub windows: Vec<RunningWindow>,
    pub apps: DirState,
    pub recent_on: bool,
    pub launches: Vec<RecentLaunch>,
    /// Now, in seconds, for the times of Recent.
    pub now: u64,
    pub card: Option<Card>,
    pub rename: Option<Naming>,
    pub menu: Option<Menu>,
    /// `Ctrl+G`: this pin waits for its partner.
    pub pairing: Option<ItemRef>,
    pub drag: Option<Drag>,
    pub picker: Option<Picker>,
}

impl State {
    pub(crate) fn new(
        board: Board,
        tools: Tools,
        show_tools: bool,
        folder: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let folders = tt_core::quick_access::KNOWN_FOLDERS
            .iter()
            .filter_map(|name| Some((name.to_uppercase(), folder(name)?)))
            .collect();
        let mut state = Self {
            editor: Editor::new(board),
            tools,
            show_tools,
            importing: false,
            query: String::new(),
            tab: Tab::Pinned,
            open: None,
            selected: None,
            rail: None,
            width: None,
            height: 600.0,
            folders,
            missing: HashSet::new(),
            running: HashMap::new(),
            windows: Vec::new(),
            apps: DirState::Unread,
            recent_on: true,
            launches: Vec::new(),
            now: 0,
            card: None,
            rename: None,
            menu: None,
            pairing: None,
            drag: None,
            picker: None,
        };
        state.select_first();
        state
    }

    /// The rail's entries: the tools that are on. Each keeps its place while filtering.
    pub(crate) fn rail_entries(&self) -> Vec<(ToolAction, &'static str)> {
        if !self.show_tools {
            return Vec::new();
        }
        RAIL_ACTIONS
            .into_iter()
            .filter(|(action, _)| self.tool(action.module()) == ToolState::On)
            .collect()
    }

    /// Whether something is typed, and whether it finds this entry of the rail.
    pub(crate) fn rail_match(&self, action: ToolAction, name: &str) -> (bool, bool) {
        let found = matches_name(name, &self.query) || matches_name(action.name(), &self.query);
        (self.filtering(), self.filtering() && found)
    }

    /// The entries the keyboard stops at: all of them, or those the filter finds.
    pub(crate) fn rail_stops(&self) -> Vec<usize> {
        self.rail_entries()
            .into_iter()
            .enumerate()
            .filter(|(_, (action, name))| {
                let (filtering, found) = self.rail_match(*action, name);
                !filtering || found
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn board(&self) -> &Board {
        self.editor.board()
    }

    pub(crate) fn item(&self, at: ItemRef) -> Option<&Item> {
        self.board().groups.get(at.group)?.items.get(at.item)
    }

    /// The pin under the keyboard, if it is one.
    pub(crate) fn selected_pin(&self) -> Option<ItemRef> {
        match &self.selected {
            Some(Sel::Slot(BoardSlot::Pin(at))) => Some(*at),
            _ => None,
        }
    }

    /// `None` for an action.
    pub(crate) fn shell_target(&self, target: &Target) -> Option<ShellTarget> {
        let path = |stored: &str| {
            let lookup = |name: &str| self.folders.get(&name.to_uppercase()).cloned();
            PathBuf::from(expand_path(stored, lookup).unwrap_or_else(|| stored.to_owned()))
        };
        match target {
            Target::Action(_) => None,
            Target::App(id) => Some(ShellTarget::App(id.clone())),
            Target::File(stored) => Some(ShellTarget::File(path(stored))),
            Target::Folder(stored) => Some(ShellTarget::Folder(path(stored))),
        }
    }

    /// Each pinned app, file and folder once.
    pub(crate) fn shell_targets(&self) -> Vec<ShellTarget> {
        let mut seen = HashSet::new();
        self.board()
            .groups
            .iter()
            .flat_map(|group| &group.items)
            .filter_map(|item| self.shell_target(&item.target))
            .filter(|target| seen.insert(target.clone()))
            .collect()
    }

    pub(crate) fn tool(&self, module: ModuleId) -> ToolState {
        self.tools.get(&module).copied().unwrap_or(ToolState::Off)
    }

    pub(crate) fn item_state(&self, item: &Item) -> ItemState {
        if let Target::Action(action) = item.target {
            return match self.tool(action.module()) {
                ToolState::On => ItemState::Normal,
                ToolState::Off | ToolState::Absent | ToolState::Failed => ItemState::ToolOff,
            };
        }
        match self.shell_target(&item.target) {
            Some(target) if self.missing.contains(&target) => ItemState::Missing,
            Some(target) if self.running.contains_key(&target) => ItemState::Running,
            _ => ItemState::Normal,
        }
    }

    pub(crate) fn filtering(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Lines in place of tiles.
    pub(crate) fn listing(&self) -> bool {
        self.filtering() || self.tab != Tab::Pinned
    }

    /// The first item; while filtering with none, the first matching entry of the rail.
    pub(crate) fn select_first(&mut self) {
        self.selected = if self.listing() {
            self.rows().iter().find_map(Row::sel)
        } else {
            self.board().slots().first().copied().map(Sel::Slot)
        };
        let rail = self.selected.is_none() && self.filtering();
        self.rail = rail.then(|| self.rail_stops().first().copied()).flatten();
    }

    /// The filter text changed: the first match is selected.
    pub(crate) fn set_query(&mut self, query: &str) {
        if self.query != query {
            query.clone_into(&mut self.query);
            self.open = None;
            self.pairing = None;
            self.menu = None;
            self.select_first();
        }
    }

    pub(crate) fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.query.clear();
        self.open = None;
        self.pairing = None;
        self.menu = None;
        self.select_first();
    }

    pub(crate) fn open_folder(&mut self, group: usize) {
        if group < self.board().groups.len() && !self.board().is_loose(group) {
            self.open = Some(group);
            self.rail = None;
            self.selected = Some(Sel::pin(ItemRef::new(group, 0)));
        }
    }

    /// Closing puts the selection on the folder's tile.
    pub(crate) fn close_folder(&mut self) {
        if let Some(group) = self.open.take() {
            self.selected = Some(Sel::folder(group));
        }
    }

    /// Drops what points at something that is no longer there.
    pub(crate) fn settle_selection(&mut self) {
        let groups = self.board().groups.len();
        self.open = self
            .open
            .filter(|g| *g < groups && !self.board().is_loose(*g));
        let there = match &self.selected {
            Some(Sel::Slot(BoardSlot::Pin(at))) => self.item(*at).is_some(),
            Some(Sel::Slot(BoardSlot::Folder(g))) => *g < groups && !self.board().is_loose(*g),
            Some(Sel::App(_)) => self.listing(),
            None => false,
        };
        let there = there
            && match (self.open, &self.selected) {
                (Some(open), Some(Sel::Slot(BoardSlot::Pin(at)))) => at.group == open,
                (Some(_), _) => false,
                (None, Some(Sel::Slot(BoardSlot::Pin(at)))) => {
                    self.listing() || self.board().is_loose(at.group)
                }
                (None, _) => true,
            };
        if !there {
            match self.open {
                Some(group) => self.selected = Some(Sel::pin(ItemRef::new(group, 0))),
                None => self.select_first(),
            }
        }
    }

    /// The grid, from what is pinned.
    pub(crate) fn style(&self) -> Style {
        let board = self.board();
        let folders = board.groups.len() - usize::from(board.loose_group().is_some());
        Style::of_board(board.tile_count(), folders)
    }

    pub(crate) fn metrics(&self) -> Metrics {
        self.style().metrics()
    }

    /// The board's width: that of its grid unless the work area is narrower.
    pub(crate) fn board_width(&self) -> f32 {
        let metrics = self.metrics();
        self.width.unwrap_or(metrics.width).min(metrics.width)
    }

    /// The height of the board with nothing filtered out.
    pub(crate) fn board_height(&self) -> f32 {
        arrange_tiles(
            self.board().tile_count(),
            &self.metrics(),
            self.board_width(),
        )
        .height
    }

    pub(crate) fn tiles(&self) -> Tiles {
        let slots = self.board().slots();
        let arranged = arrange_tiles(slots.len(), &self.metrics(), self.board_width());
        Tiles {
            tiles: slots.into_iter().zip(arranged.tiles).collect(),
            columns: arranged.columns,
            height: arranged.height,
        }
    }

    /// The top of the board inside the popup.
    pub(crate) fn board_y(&self) -> f32 {
        HEADER_HEIGHT + VIEWS_HEIGHT + self.metrics().top
    }

    /// The open folder, or the one a member is being dragged out of.
    pub(crate) fn panel_group(&self) -> Option<usize> {
        self.open.or_else(|| match self.drag.as_ref()?.source {
            Source::Member(at) => Some(at.group),
            _ => None,
        })
    }

    /// Where the folder panel is, in popup coordinates, and its member tiles.
    pub(crate) fn panel(&self) -> Option<(usize, FolderPanelLayout)> {
        let group = self.panel_group()?;
        let count = self.board().groups.get(group)?.items.len();
        let room = self.height - HEADER_HEIGHT - VIEWS_HEIGHT - BOTTOM;
        let outer = self.board_width() + 2.0 * self.metrics().side;
        let mut layout = arrange_folder_panel(count, outer, room);
        layout.panel.y += HEADER_HEIGHT + VIEWS_HEIGHT;
        Some((group, layout))
    }

    /// Moves the selection over what is shown and the rail. `true` means the keyboard belongs
    /// in the filter field now.
    pub(crate) fn step(&mut self, direction: Direction) -> bool {
        let shown: Vec<(Sel, Rect)> = if self.listing() {
            let rows = self.rows();
            let stops = rows.iter().enumerate().filter_map(|(i, row)| {
                let rect = Rect::new(0.0, i as f32 * LINE, self.board_width(), LINE);
                row.sel().map(|sel| (sel, rect))
            });
            stops.collect()
        } else if let Some((group, layout)) = self.panel().filter(|_| self.open.is_some()) {
            let members = layout.tiles.iter().enumerate();
            members
                .map(|(i, rect)| (Sel::pin(ItemRef::new(group, i)), *rect))
                .collect()
        } else {
            let tiles = self.tiles().tiles.into_iter();
            tiles.map(|(slot, rect)| (Sel::Slot(slot), rect)).collect()
        };
        let count = shown.len();
        let rail_stops = self.rail_stops();
        let x = self.board_width() + 2.0 * self.metrics().side;
        let rail = rail_stops.iter().filter(|_| self.open.is_none()).map(|&i| {
            let y = RAIL_TOP + i as f32 * RAIL_STEP;
            Rect::new(x, y, 36.0, 36.0)
        });
        let rects: Vec<Rect> = shown.iter().map(|(_, rect)| *rect).chain(rail).collect();
        let from = match self.rail {
            Some(i) => rail_stops.iter().position(|&s| s == i).map(|at| count + at),
            None => shown
                .iter()
                .position(|(sel, _)| Some(sel) == self.selected.as_ref()),
        };
        let choose = |state: &mut Self, stop: usize| match shown.get(stop) {
            Some((sel, _)) => (state.selected, state.rail) = (Some(sel.clone()), None),
            None => {
                if let Some(&entry) = rail_stops.get(stop - count) {
                    (state.selected, state.rail) = (None, Some(entry));
                }
            }
        };
        let Some(from) = from else {
            choose(self, 0);
            return direction == Direction::Up;
        };
        // up and down stay on the board or in the rail; left and right cross over
        let zone = match direction {
            Direction::Up | Direction::Down if from < count => 0..count,
            Direction::Up | Direction::Down => count..rects.len(),
            Direction::Left | Direction::Right => 0..rects.len(),
        };
        match navigate(&rects[zone.clone()], from - zone.start, direction) {
            Move::To(to) => choose(self, zone.start + to),
            Move::Filter => return true,
            Move::Stay => {}
        }
        false
    }

    /// `Ctrl+arrow`: moves what is selected, on the board or in the open folder.
    pub(crate) fn nudge(&mut self, direction: Direction) -> bool {
        if self.listing() {
            return false;
        }
        if let Some(group) = self.open {
            let Some(at) = self.selected_pin() else {
                return false;
            };
            let columns = self.panel().map_or(1, |(_, layout)| layout.columns);
            let moved = self
                .editor
                .nudge_in_folder(group, at.item, direction, columns);
            if let Some(to) = moved {
                self.selected = Some(Sel::pin(to));
            }
            return moved.is_some();
        }
        let tiles = self.tiles();
        let from = tiles
            .tiles
            .iter()
            .position(|(slot, _)| Some(Sel::Slot(*slot)) == self.selected);
        let Some(from) = from else {
            return false;
        };
        let moved = self.editor.nudge_slot(from, direction, tiles.columns);
        if let Some(to) = moved {
            self.selected = self.board().slots().get(to).copied().map(Sel::Slot);
        }
        moved.is_some()
    }

    /// The header hint for the selection.
    pub(crate) fn hint(&self) -> &'static str {
        let running = self
            .selected_pin()
            .and_then(|at| self.item(at))
            .is_some_and(|item| self.item_state(item) == ItemState::Running);
        if self.importing {
            return text::IMPORTING;
        }
        let chosen = self.selected.is_some() || self.rail.is_some();
        text::hint(running, self.filtering() && chosen)
    }

    /// The open windows that belong to a target whose exe is `exe`.
    pub(crate) fn windows_of(&self, target: &ShellTarget, exe: Option<&str>) -> Vec<RunningWindow> {
        let pinned = tt_core::quick_access::Pinned {
            app_id: match target {
                ShellTarget::App(id) => Some(id.clone()),
                ShellTarget::File(_) | ShellTarget::Folder(_) => None,
            },
            exe_path: exe.map(str::to_owned),
        };
        let facts: Vec<_> = self.windows.iter().map(|w| w.facts.clone()).collect();
        matching_windows(&pinned, &facts)
            .into_iter()
            .map(|i| self.windows[i].clone())
            .collect()
    }

    /// Records the windows of each target that has some.
    pub(crate) fn set_windows(
        &mut self,
        exes: &HashMap<ShellTarget, Option<PathBuf>>,
        windows: Vec<RunningWindow>,
    ) {
        self.windows = windows;
        self.running.clear();
        for (target, exe) in exes {
            let exe = exe.as_ref().map(|path| path.to_string_lossy().into_owned());
            let found = self.windows_of(target, exe.as_deref());
            if !found.is_empty() {
                self.running.insert(target.clone(), found);
            }
        }
    }
}
