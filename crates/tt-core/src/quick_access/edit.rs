//! Edits of the board, each undoable, for as long as the popup is open.

use std::collections::VecDeque;

use crate::fold::fold;

use super::{
    Board, BoardSlot, Color, Direction, Group, Item, Target, next_folder_color,
    propose_folder_name, text,
};

mod folders;
mod moves;
#[cfg(test)]
mod tests;

pub use folders::{FolderError, Grouped};

pub const MAX_UNDO: usize = 50;

/// Zero-based positions of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemRef {
    pub group: usize,
    pub item: usize,
}

impl ItemRef {
    pub fn new(group: usize, item: usize) -> Self {
        Self { group, item }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AddError {
    #[error("Already added.")]
    AlreadyAdded,
    #[error("no such item or group")]
    NotFound,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub at: ItemRef,
    pub message: String,
}

/// The board being shown and its undo history. An edit that changes nothing records no step.
#[derive(Clone, Debug)]
pub struct Editor {
    board: Board,
    history: VecDeque<Board>,
    /// The board as it was when a drag began.
    gesture: Option<Board>,
}

impl Editor {
    pub fn new(board: Board) -> Self {
        Self {
            board,
            history: VecDeque::new(),
            gesture: None,
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    /// `false` when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        let Some(board) = self.history.pop_back() else {
            return false;
        };
        self.board = board;
        true
    }

    /// Starts a drag: the moves until [`end_gesture`](Self::end_gesture) are one step.
    pub fn begin_gesture(&mut self) {
        self.gesture.get_or_insert_with(|| self.board.clone());
    }

    pub fn end_gesture(&mut self) {
        if let Some(before) = self.gesture.take()
            && before != self.board
        {
            self.push(before);
        }
    }

    /// Esc during a drag.
    pub fn cancel_gesture(&mut self) {
        if let Some(before) = self.gesture.take() {
            self.board = before;
        }
    }

    fn push(&mut self, before: Board) {
        if self.history.len() == MAX_UNDO {
            self.history.pop_front();
        }
        self.history.push_back(before);
    }

    /// Runs a change and records it unless it left the board as it was.
    fn change<T>(&mut self, edit: impl FnOnce(&mut Board) -> T) -> T {
        if self.gesture.is_some() {
            return edit(&mut self.board);
        }
        let before = self.board.clone();
        let result = edit(&mut self.board);
        if before != self.board {
            self.push(before);
        }
        result
    }

    fn item(&self, at: ItemRef) -> Option<&Item> {
        self.board.groups.get(at.group)?.items.get(at.item)
    }

    fn contains(&self, item: &Item, except: Option<ItemRef>) -> bool {
        self.board.groups.iter().enumerate().any(|(g, group)| {
            group.items.iter().enumerate().any(|(i, other)| {
                Some(ItemRef::new(g, i)) != except && other.target.same_as(&item.target)
            })
        })
    }

    /// Whether the picker shows the item as `Added`.
    pub fn has(&self, item: &Item) -> bool {
        self.contains(item, None)
    }

    /// Adds at the end of `group`, or of the first group. With no groups, a Grey `Apps` group
    /// is created.
    pub fn add(&mut self, group: Option<usize>, item: Item) -> Result<Added, AddError> {
        if self.has(&item) {
            return Err(AddError::AlreadyAdded);
        }
        let group = group.unwrap_or(0);
        if !self.board.groups.is_empty() && group >= self.board.groups.len() {
            return Err(AddError::NotFound);
        }
        Ok(self.change(|board| {
            if board.groups.is_empty() {
                board.groups.push(Group::new(text::FIRST_APPS_GROUP_NAME));
            }
            let entry = &mut board.groups[group];
            let message = text::added(item.display_name(), &entry.name);
            entry.items.push(item);
            let at = ItemRef::new(group, entry.items.len() - 1);
            Added { at, message }
        }))
    }

    /// Appends the pins of Start that the board does not hold yet, in order, to the `Pinned`
    /// group, which is created at the front if there is none. One step. Returns how many.
    pub fn import(&mut self, items: Vec<Item>) -> usize {
        self.change(|board| {
            let mut new: Vec<Item> = Vec::new();
            for item in items {
                let name = fold(item.display_name());
                // the same app may be pinned by hand under its other identity
                let held = board
                    .groups
                    .iter()
                    .flat_map(|group| &group.items)
                    .chain(&new);
                let mut held = held.filter(|other| !matches!(other.target, Target::Action(_)));
                if !held.any(|other| {
                    other.target.same_as(&item.target) || fold(other.display_name()) == name
                }) {
                    new.push(item);
                }
            }
            let count = new.len();
            if count == 0 {
                return 0;
            }
            let at = board.loose_group().unwrap_or_else(|| board.ensure_loose());
            board.groups[at].items.extend(new);
            count
        })
    }

    /// The message to show, or `None` if there is no such item.
    pub fn remove(&mut self, at: ItemRef) -> Option<String> {
        let message = text::removed(self.item(at)?.display_name());
        self.change(|board| board.groups[at.group].items.remove(at.item));
        Some(message)
    }

    /// An empty name keeps the old one.
    pub fn rename_item(&mut self, at: ItemRef, name: &str) {
        let name = name.trim();
        if name.is_empty() || self.item(at).is_none() {
            return;
        }
        self.change(|board| {
            let item = &mut board.groups[at.group].items[at.item];
            if name != item.display_name() {
                let is_default = name == item.default_name();
                item.name = (!is_default).then(|| name.to_owned());
            }
        });
    }

    /// Points an item at a new target, keeping its custom name; `found.name` is used only when
    /// it has none.
    pub fn locate(&mut self, at: ItemRef, found: Item) -> Result<String, AddError> {
        if self.item(at).is_none() {
            return Err(AddError::NotFound);
        }
        if self.contains(&found, Some(at)) {
            return Err(AddError::AlreadyAdded);
        }
        Ok(self.change(|board| {
            let item = &mut board.groups[at.group].items[at.item];
            item.target = found.target;
            item.name = item.name.take().or(found.name);
            text::located(item.display_name())
        }))
    }

    fn edit_group(&mut self, group: usize, edit: impl FnOnce(&mut Group)) {
        if group < self.board.groups.len() {
            self.change(|board| edit(&mut board.groups[group]));
        }
    }

    /// An empty name keeps the old one.
    pub fn rename_group(&mut self, group: usize, name: &str) {
        let name = name.trim();
        if !name.is_empty() {
            self.edit_group(group, |g| name.clone_into(&mut g.name));
        }
    }

    pub fn set_color(&mut self, group: usize, color: Color) {
        self.edit_group(group, |g| g.color = color);
    }

    pub fn delete_group(&mut self, group: usize) -> Option<String> {
        let entry = self.board.groups.get(group)?;
        let message = text::deleted_group(&entry.name, entry.items.len());
        self.change(|board| board.groups.remove(group));
        Some(message)
    }

    /// Appends a group in the first unused hue and returns its position.
    pub fn new_group(&mut self) -> usize {
        self.change(|board| {
            let mut group = Group::new(text::NEW_GROUP_NAME);
            group.color = Color::ALL
                .iter()
                .copied()
                .filter(|color| *color != Color::Neutral)
                .find(|color| board.groups.iter().all(|g| g.color != *color))
                .unwrap_or(Color::Neutral);
            board.groups.push(group);
            board.groups.len() - 1
        })
    }
}
