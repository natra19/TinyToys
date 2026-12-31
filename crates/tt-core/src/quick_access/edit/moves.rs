//! Moving items and groups, by drag or by Ctrl+arrow.

use super::{Direction, Editor, ItemRef};

impl Editor {
    /// Moves an item so that it ends up at position `index` of `to_group` (clamped), and returns
    /// where it is.
    pub fn move_item(&mut self, from: ItemRef, to_group: usize, index: usize) -> Option<ItemRef> {
        self.item(from)?;
        if to_group >= self.board.groups.len() {
            return None;
        }
        Some(self.change(|board| {
            let item = board.groups[from.group].items.remove(from.item);
            let items = &mut board.groups[to_group].items;
            let index = index.min(items.len());
            items.insert(index, item);
            ItemRef::new(to_group, index)
        }))
    }

    /// Moves a group to position `to` (clamped) and returns that position.
    pub fn move_group(&mut self, from: usize, to: usize) -> Option<usize> {
        if from >= self.board.groups.len() {
            return None;
        }
        let to = to.min(self.board.groups.len() - 1);
        self.change(|board| {
            let group = board.groups.remove(from);
            board.groups.insert(to, group);
        });
        Some(to)
    }

    /// Ctrl+arrow on an item. `cols` is the width of its block, which gives the items per row.
    /// At an edge the item goes to the previous or next group. `None`: it did not move.
    pub fn nudge_item(
        &mut self,
        at: ItemRef,
        direction: Direction,
        cols: usize,
    ) -> Option<ItemRef> {
        self.item(at)?;
        let group = &self.board.groups[at.group];
        let (count, step) = (group.items.len(), cols.max(1));
        let within = match direction {
            Direction::Left => at.item.checked_sub(1),
            Direction::Right => Some(at.item + 1).filter(|i| *i < count),
            Direction::Up => at.item.checked_sub(step),
            // from a row above the last, a short last row takes it at its end
            Direction::Down => {
                (at.item / step < (count - 1) / step).then(|| (at.item + step).min(count - 1))
            }
        };
        if let Some(index) = within {
            return self.move_item(at, at.group, index);
        }
        match direction {
            Direction::Left | Direction::Up => {
                let group = at.group.checked_sub(1)?;
                self.move_item(at, group, usize::MAX)
            }
            Direction::Right | Direction::Down => self.move_item(at, at.group + 1, 0),
        }
    }

    /// Ctrl+arrow on a block header: Left and Up move it earlier, Right and Down later.
    pub fn nudge_group(&mut self, group: usize, direction: Direction) -> Option<usize> {
        let to = match direction {
            Direction::Left | Direction::Up => group.checked_sub(1)?,
            Direction::Right | Direction::Down => group + 1,
        };
        if to >= self.board.groups.len() {
            return None;
        }
        self.move_group(group, to)
    }
}
