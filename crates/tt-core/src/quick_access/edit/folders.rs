//! Folder tile operations: grouping two pins, adding to a folder, moving slots, moving out,
//! auto-dissolving a 1-item folder, ungrouping, deleting, and keyboard nudging.

use super::{
    Board, BoardSlot, Direction, Editor, Group, Item, ItemRef, next_folder_color,
    propose_folder_name, text,
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FolderError {
    #[error("This group contains data from another version.")]
    UnknownData,
    #[error("no such group")]
    NotFound,
    #[error("not a folder")]
    NotFolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grouped {
    pub folder: usize,
    pub slot: usize,
    pub name: String,
}

/// Logical entry in a board slot list while rebuilding `Board` order.
enum SlotEntry {
    Pin(Item),
    Folder(usize),
}

/// Rewrites loose group items and every folder's `at` index so `Board::slots()` matches `entries`.
fn apply_slots(board: &mut Board, entries: Vec<SlotEntry>) {
    let has_loose_pins = entries.iter().any(|e| matches!(e, SlotEntry::Pin(_)));
    let loose_g = if has_loose_pins {
        Some(board.ensure_loose())
    } else {
        board.loose_group()
    };
    let mut loose_items = Vec::new();
    for (slot_idx, entry) in entries.into_iter().enumerate() {
        match entry {
            SlotEntry::Pin(item) => loose_items.push(item),
            SlotEntry::Folder(g) => {
                if let Some(group) = board.groups.get_mut(g) {
                    group.at = Some(slot_idx);
                }
            }
        }
    }
    if let Some(g) = loose_g {
        board.groups[g].items = loose_items;
    }
}

/// Snapshots current board slots into owned `SlotEntry`s (draining the loose group's items).
fn take_slots(board: &mut Board) -> Vec<SlotEntry> {
    let current = board.slots();
    let loose_g = board.loose_group();
    let mut loose_items: Vec<Option<Item>> = loose_g
        .map(|g| {
            std::mem::take(&mut board.groups[g].items)
                .into_iter()
                .map(Some)
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::with_capacity(current.len());
    for slot in current {
        match slot {
            BoardSlot::Pin(at) => {
                if let Some(item) = loose_items.get_mut(at.item).and_then(Option::take) {
                    out.push(SlotEntry::Pin(item));
                }
            }
            BoardSlot::Folder(g) => out.push(SlotEntry::Folder(g)),
        }
    }
    out
}

/// If `folder_g` is a non-loose folder with exactly 1 item and no unknown data, dissolves it in
/// place: its remaining item replaces the folder's slot in the loose group.
/// Returns `true` if dissolved.
fn dissolve_if_single(board: &mut Board, folder_g: usize) -> bool {
    if board.is_loose(folder_g) {
        return false;
    }
    let Some(group) = board.groups.get(folder_g) else {
        return false;
    };
    if group.items.len() != 1 || group.has_unknown_data() {
        return false;
    }
    let had_loose = board.loose_group().is_some();
    let loose_g = board.ensure_loose();
    let folder_g = if !had_loose && loose_g == 0 {
        folder_g + 1
    } else {
        folder_g
    };
    let mut entries = take_slots(board);
    let item = board.groups[folder_g].items.remove(0);
    board.groups.remove(folder_g);
    for entry in &mut entries {
        match entry {
            SlotEntry::Folder(g) if *g == folder_g => {
                *entry = SlotEntry::Pin(item.clone());
            }
            SlotEntry::Folder(g) if *g > folder_g => {
                *g -= 1;
            }
            _ => {}
        }
    }
    apply_slots(board, entries);
    true
}

impl Editor {
    /// Groups two pins into a new folder at `target`'s board slot (`target` first, `source`
    /// second). One undo step.
    pub fn group_pins(&mut self, target: ItemRef, source: ItemRef) -> Option<Grouped> {
        if target == source {
            return None;
        }
        self.item(target)?;
        self.item(source)?;
        if !self.board.is_loose(target.group) {
            return None;
        }
        self.change(|board| {
            let target_name = board.groups[target.group].items[target.item]
                .display_name()
                .to_owned();
            let source_name = board.groups[source.group].items[source.item]
                .display_name()
                .to_owned();
            let existing: Vec<String> = board.groups.iter().map(|g| g.name.clone()).collect();
            let existing_refs: Vec<&str> = existing.iter().map(String::as_str).collect();
            let name = propose_folder_name(&target_name, &source_name, &existing_refs);

            let loose_g = board.loose_group()?;
            let used_colors: Vec<_> = board
                .groups
                .iter()
                .enumerate()
                .filter(|(g, _)| *g != loose_g)
                .map(|(_, group)| group.color)
                .collect();
            let folder_count = used_colors.len();
            let color = next_folder_color(&used_colors, folder_count);

            let slots_before = board.slots();
            let target_slot = slots_before
                .iter()
                .position(|s| *s == BoardSlot::Pin(target))?;
            let source_slot = slots_before
                .iter()
                .position(|s| *s == BoardSlot::Pin(source));

            // Remove source first if from a folder; if both are loose we extract via take_slots.
            let mut entries = take_slots(board);
            let source_from_folder = (!board.is_loose(source.group)).then_some(source.group);
            let (target_item, source_item) = if let Some(src_slot) = source_slot {
                // Both are loose pins in `entries`.
                let (hi, lo) = if src_slot > target_slot {
                    (src_slot, target_slot)
                } else {
                    (target_slot, src_slot)
                };
                let hi_entry = entries.remove(hi);
                let lo_entry = entries.remove(lo);
                let (t_entry, s_entry) = if src_slot > target_slot {
                    (lo_entry, hi_entry)
                } else {
                    (hi_entry, lo_entry)
                };
                match (t_entry, s_entry) {
                    (SlotEntry::Pin(t), SlotEntry::Pin(s)) => (t, s),
                    _ => return None,
                }
            } else {
                let SlotEntry::Pin(t) = entries.remove(target_slot) else {
                    return None;
                };
                let s = board.groups[source.group].items.remove(source.item);
                (t, s)
            };

            let insert_at = match source_slot {
                Some(src) if src < target_slot => target_slot - 1,
                _ => target_slot,
            };

            let mut folder = Group::new(name.clone());
            folder.color = color;
            folder.items = vec![target_item, source_item];
            let new_g = board.groups.len();
            board.groups.push(folder);
            entries.insert(insert_at, SlotEntry::Folder(new_g));
            apply_slots(board, entries);

            let mut final_g = new_g;
            if let Some(src_g) = source_from_folder
                && dissolve_if_single(board, src_g)
                && src_g < final_g
            {
                final_g -= 1;
            }
            let final_slot = board
                .slots()
                .iter()
                .position(|s| *s == BoardSlot::Folder(final_g))
                .unwrap_or(insert_at);
            Some(Grouped {
                folder: final_g,
                slot: final_slot,
                name,
            })
        })
    }

    /// Renames a just-created folder WITHOUT pushing a second Undo step, so creation + initial
    /// name remain one Undo step.
    pub fn rename_group_initial(&mut self, group: usize, name: &str) {
        let name = name.trim();
        if !name.is_empty()
            && let Some(entry) = self.board.groups.get_mut(group)
        {
            name.clone_into(&mut entry.name);
        }
    }

    /// Appends `source` to the end of `folder_group`. If `source` came from another folder that
    /// drops to 1 item (and has no unknown data), dissolves that source folder too.
    pub fn add_to_folder(&mut self, source: ItemRef, folder_group: usize) -> Option<ItemRef> {
        self.item(source)?;
        if folder_group >= self.board.groups.len()
            || self.board.is_loose(folder_group)
            || source.group == folder_group
        {
            return None;
        }
        self.change(|board| {
            let source_was_loose = board.is_loose(source.group);
            let mut entries = take_slots(board);
            let item = if source_was_loose {
                let pin_idx = entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| matches!(e, SlotEntry::Pin(_)))
                    .nth(source.item)
                    .map(|(i, _)| i)?;
                match entries.remove(pin_idx) {
                    SlotEntry::Pin(item) => item,
                    SlotEntry::Folder(_) => return None,
                }
            } else {
                board.groups[source.group].items.remove(source.item)
            };
            board.groups[folder_group].items.push(item);
            let idx = board.groups[folder_group].items.len() - 1;
            apply_slots(board, entries);

            let mut final_g = folder_group;
            if !source_was_loose
                && dissolve_if_single(board, source.group)
                && source.group < final_g
            {
                final_g -= 1;
            }
            Some(ItemRef::new(final_g, idx))
        })
    }

    /// Reorders any board tile (loose pin or folder) from `from_slot` to `to_slot`.
    /// Returns `true` if the order changed.
    pub fn move_slot(&mut self, from_slot: usize, to_slot: usize) -> bool {
        let count = self.board.tile_count();
        if from_slot >= count || to_slot >= count || from_slot == to_slot {
            return false;
        }
        self.change(|board| {
            let mut entries = take_slots(board);
            if from_slot >= entries.len() || to_slot >= entries.len() {
                apply_slots(board, entries);
                return false;
            }
            let moving = entries.remove(from_slot);
            entries.insert(to_slot, moving);
            apply_slots(board, entries);
            true
        })
    }

    /// Moves a member out of its folder onto the Pinned board at `insert_slot` (or immediately
    /// after the folder when `None`). Auto-dissolves the folder if only 1 item remains and it has
    /// no unknown data.
    pub fn move_out_of_folder(
        &mut self,
        from: ItemRef,
        insert_slot: Option<usize>,
    ) -> Option<ItemRef> {
        self.item(from)?;
        if self.board.is_loose(from.group) {
            return None;
        }
        self.change(|board| {
            let had_loose = board.loose_group().is_some();
            let loose_g = board.ensure_loose();
            let folder_g = if !had_loose && loose_g == 0 {
                from.group + 1
            } else {
                from.group
            };
            let mut entries = take_slots(board);
            let folder_slot = entries
                .iter()
                .position(|e| matches!(e, SlotEntry::Folder(g) if *g == folder_g))
                .unwrap_or(entries.len());
            let item = board.groups[folder_g].items.remove(from.item);
            let at = insert_slot.unwrap_or(folder_slot + 1).min(entries.len());
            entries.insert(at, SlotEntry::Pin(item));
            // Track which pin index in loose group this item lands at.
            let loose_idx_before_dissolve = entries[..at]
                .iter()
                .filter(|e| matches!(e, SlotEntry::Pin(_)))
                .count();
            apply_slots(board, entries);

            let dissolved = dissolve_if_single(board, folder_g);
            let loose_g = board.loose_group()?;
            let loose_idx = if dissolved && folder_slot < at {
                // Remaining folder item became a loose pin before our inserted pin.
                loose_idx_before_dissolve + 1
            } else {
                loose_idx_before_dissolve
            };
            Some(ItemRef::new(
                loose_g,
                loose_idx.min(board.groups[loose_g].items.len().saturating_sub(1)),
            ))
        })
    }

    /// Reorders an item within its folder.
    pub fn reorder_in_folder(&mut self, group: usize, from: usize, to: usize) -> Option<ItemRef> {
        let len = self.board.groups.get(group)?.items.len();
        if from >= len || to >= len || from == to {
            return None;
        }
        Some(self.change(|board| {
            let item = board.groups[group].items.remove(from);
            board.groups[group].items.insert(to, item);
            ItemRef::new(group, to)
        }))
    }

    /// Removes a pin; if it belonged to a folder that drops to 1 item (and has no unknown data),
    /// dissolves the folder in place in the same Undo step.
    pub fn remove_pin(&mut self, at: ItemRef) -> Option<String> {
        let message = text::removed(self.item(at)?.display_name());
        let was_loose = self.board.is_loose(at.group);
        self.change(|board| {
            if was_loose {
                let mut entries = take_slots(board);
                if let Some(slot_idx) = entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| matches!(e, SlotEntry::Pin(_)))
                    .nth(at.item)
                    .map(|(i, _)| i)
                {
                    entries.remove(slot_idx);
                }
                apply_slots(board, entries);
            } else {
                board.groups[at.group].items.remove(at.item);
                dissolve_if_single(board, at.group);
            }
        });
        Some(message)
    }

    /// Dissolves a folder, putting its members in order at the folder's board slot.
    pub fn ungroup_folder(&mut self, group: usize) -> Result<String, FolderError> {
        let Some(entry) = self.board.groups.get(group) else {
            return Err(FolderError::NotFound);
        };
        if self.board.is_loose(group) {
            return Err(FolderError::NotFolder);
        }
        if entry.has_unknown_data() {
            return Err(FolderError::UnknownData);
        }
        let name = entry.name.clone();
        self.change(|board| {
            let had_loose = board.loose_group().is_some();
            let loose_g = board.ensure_loose();
            let folder_g = if !had_loose && loose_g == 0 {
                group + 1
            } else {
                group
            };
            let mut entries = take_slots(board);
            let members: Vec<Item> = std::mem::take(&mut board.groups[folder_g].items);
            board.groups.remove(folder_g);
            let mut new_entries = Vec::with_capacity(entries.len() + members.len());
            for entry in entries.drain(..) {
                match entry {
                    SlotEntry::Folder(g) if g == folder_g => {
                        for item in members.iter().cloned() {
                            new_entries.push(SlotEntry::Pin(item));
                        }
                    }
                    SlotEntry::Folder(g) if g > folder_g => {
                        new_entries.push(SlotEntry::Folder(g - 1));
                    }
                    other => new_entries.push(other),
                }
            }
            apply_slots(board, new_entries);
        });
        Ok(text::ungrouped(&name))
    }

    /// Deletes a folder and its pins after confirmation. Refuses if the folder holds unknown data.
    pub fn delete_folder(&mut self, group: usize) -> Result<String, FolderError> {
        let Some(entry) = self.board.groups.get(group) else {
            return Err(FolderError::NotFound);
        };
        if self.board.is_loose(group) {
            return Err(FolderError::NotFolder);
        }
        if entry.has_unknown_data() {
            return Err(FolderError::UnknownData);
        }
        let message = text::deleted_group(&entry.name, entry.items.len());
        self.change(|board| {
            let mut entries = take_slots(board);
            board.groups.remove(group);
            let mut new_entries = Vec::with_capacity(entries.len());
            for entry in entries.drain(..) {
                match entry {
                    SlotEntry::Folder(g) if g == group => {}
                    SlotEntry::Folder(g) if g > group => {
                        new_entries.push(SlotEntry::Folder(g - 1));
                    }
                    other => new_entries.push(other),
                }
            }
            apply_slots(board, new_entries);
        });
        Ok(message)
    }

    /// Pins an item into `folder` (if `Some`), or appends to the loose group (creating a neutral
    /// `Pinned` group if none exists).
    pub fn pin_item(
        &mut self,
        folder: Option<usize>,
        item: Item,
    ) -> Result<super::Added, super::AddError> {
        if self.has(&item) {
            return Err(super::AddError::AlreadyAdded);
        }
        if let Some(g) = folder
            && g >= self.board.groups.len()
        {
            return Err(super::AddError::NotFound);
        }
        Ok(self.change(|board| {
            if let Some(g) = folder {
                let entry = &mut board.groups[g];
                let message = text::added(item.display_name(), &entry.name);
                entry.items.push(item);
                let at = ItemRef::new(g, entry.items.len() - 1);
                return super::Added { at, message };
            }
            let loose_g = board.ensure_loose();
            let mut entries = take_slots(board);
            let group_name = board.groups[loose_g].name.clone();
            let message = text::added(item.display_name(), &group_name);
            entries.push(SlotEntry::Pin(item));
            apply_slots(board, entries);
            let idx = board.groups[loose_g].items.len() - 1;
            super::Added {
                at: ItemRef::new(loose_g, idx),
                message,
            }
        }))
    }

    /// Ctrl+arrow on a flat Pinned board of `cols` columns: moves slot `from` one step in
    /// `direction` and returns its new slot index.
    pub fn nudge_slot(&mut self, from: usize, direction: Direction, cols: usize) -> Option<usize> {
        let count = self.board.tile_count();
        let step = cols.max(1);
        if from >= count || count <= 1 {
            return None;
        }
        let to = match direction {
            Direction::Left => from.checked_sub(1)?,
            Direction::Right => (from + 1 < count).then_some(from + 1)?,
            Direction::Up => from.checked_sub(step)?,
            Direction::Down => {
                (from / step < (count - 1) / step).then(|| (from + step).min(count - 1))?
            }
        };
        self.move_slot(from, to).then_some(to)
    }

    /// Ctrl+arrow inside an open folder of `cols` columns.
    pub fn nudge_in_folder(
        &mut self,
        group: usize,
        from: usize,
        direction: Direction,
        cols: usize,
    ) -> Option<ItemRef> {
        let count = self.board.groups.get(group)?.items.len();
        let step = cols.max(1);
        if from >= count || count <= 1 {
            return None;
        }
        let to = match direction {
            Direction::Left => from.checked_sub(1)?,
            Direction::Right => (from + 1 < count).then_some(from + 1)?,
            Direction::Up => from.checked_sub(step)?,
            Direction::Down => {
                (from / step < (count - 1) / step).then(|| (from + step).min(count - 1))?
            }
        };
        self.reorder_in_folder(group, from, to)
    }
}
