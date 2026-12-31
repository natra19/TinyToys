//! Pure drop-target resolution from pointer coordinates and tile rectangles.
//!
//! No hover delay: pointer over the centre of another tile arms grouping (or adding to a folder)
//! immediately; edges reorder immediately.

use super::{COLUMN_GAP, Rect};

#[cfg(test)]
mod tests;

/// Minimum fraction of a tile's width dedicated to its centre grouping/add zone.
pub const CENTRE_RATIO: f32 = 0.56;
/// Vertical inset for the edge insertion line inside a tile's height.
pub const LINE_INSET_Y: f32 = 6.0;

/// One tile on the board, in board-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileHit {
    pub slot: usize,
    pub is_folder: bool,
    pub rect: Rect,
}

/// Resolved drop target on the Pinned board.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropTarget {
    None,
    InsertBefore {
        slot: usize,
        line_x: f32,
        line_y: f32,
        line_h: f32,
    },
    InsertAfter {
        slot: usize,
        line_x: f32,
        line_y: f32,
        line_h: f32,
    },
    /// Create a new folder with this loose pin (target first, dragged pin second).
    GroupWith {
        slot: usize,
    },
    /// Append the dragged pin to the end of this folder.
    AddToFolder {
        slot: usize,
    },
}

/// Resolved drop target while dragging a member inside an opened folder panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FolderDrop {
    /// Pointer left the folder panel: close the panel and continue dragging over the board.
    OutsidePanel,
    None,
    InsertBefore {
        index: usize,
        line_x: f32,
        line_y: f32,
        line_h: f32,
    },
    InsertAfter {
        index: usize,
        line_x: f32,
        line_y: f32,
        line_h: f32,
    },
}

/// Resolves the drop target on the Pinned board for pointer `(x, y)` in board coordinates.
///
/// `source_slot` is `Some(slot)` when dragging a tile already on the board, or `None` when
/// dragging an item out of an opened folder onto the board.
/// When `source_is_folder` is `true`, dropping over any tile's centre resolves to an edge
/// reorder instead (no folder in a folder, no merging).
pub fn hit_board(
    tiles: &[TileHit],
    x: f32,
    y: f32,
    source_slot: Option<usize>,
    source_is_folder: bool,
) -> DropTarget {
    let half_gap = COLUMN_GAP / 2.0;
    let found = tiles.iter().find(|tile| {
        x >= tile.rect.x - half_gap
            && x <= tile.rect.right() + half_gap
            && y >= tile.rect.y
            && y <= tile.rect.bottom()
    });
    let Some(tile) = found else {
        return DropTarget::None;
    };
    if source_slot == Some(tile.slot) {
        return DropTarget::None;
    }
    let line_y = tile.rect.y + LINE_INSET_Y;
    let line_h = (tile.rect.height - 2.0 * LINE_INSET_Y).max(8.0);
    let left_line = tile.rect.x - half_gap;
    let right_line = tile.rect.right() + half_gap;

    if source_is_folder {
        let mid = tile.rect.x + tile.rect.width / 2.0;
        return if x < mid {
            DropTarget::InsertBefore {
                slot: tile.slot,
                line_x: left_line,
                line_y,
                line_h,
            }
        } else {
            DropTarget::InsertAfter {
                slot: tile.slot,
                line_x: right_line,
                line_y,
                line_h,
            }
        };
    }

    let centre_w = (tile.rect.width * CENTRE_RATIO).max(tile.rect.width * 0.5);
    let edge = (tile.rect.width - centre_w) / 2.0;
    let centre_left = tile.rect.x + edge;
    let centre_right = tile.rect.right() - edge;

    if x < centre_left {
        DropTarget::InsertBefore {
            slot: tile.slot,
            line_x: left_line,
            line_y,
            line_h,
        }
    } else if x > centre_right {
        DropTarget::InsertAfter {
            slot: tile.slot,
            line_x: right_line,
            line_y,
            line_h,
        }
    } else if tile.is_folder {
        DropTarget::AddToFolder { slot: tile.slot }
    } else {
        DropTarget::GroupWith { slot: tile.slot }
    }
}

/// Resolves the drop target while dragging member `source_index` inside an opened folder panel.
/// Coordinates are in popup/board space matching `panel` and `tiles`.
pub fn hit_folder_panel(
    panel: Rect,
    tiles: &[Rect],
    x: f32,
    y: f32,
    source_index: usize,
) -> FolderDrop {
    if x < panel.x || x > panel.right() || y < panel.y || y > panel.bottom() {
        return FolderDrop::OutsidePanel;
    }
    let half_gap = COLUMN_GAP / 2.0;
    let found = tiles.iter().enumerate().find(|(_, rect)| {
        x >= rect.x - half_gap && x <= rect.right() + half_gap && y >= rect.y && y <= rect.bottom()
    });
    let Some((index, rect)) = found else {
        return FolderDrop::None;
    };
    if index == source_index {
        return FolderDrop::None;
    }
    let line_y = rect.y + LINE_INSET_Y;
    let line_h = (rect.height - 2.0 * LINE_INSET_Y).max(8.0);
    let mid = rect.x + rect.width / 2.0;
    if x < mid {
        FolderDrop::InsertBefore {
            index,
            line_x: rect.x - half_gap,
            line_y,
            line_h,
        }
    } else {
        FolderDrop::InsertAfter {
            index,
            line_x: rect.right() + half_gap,
            line_y,
            line_h,
        }
    }
}

/// Whether the pointer is over the Pinned tab drop target (for dragging from All apps / Recent /
/// Search).
pub fn hit_pinned_tab(tab: Rect, x: f32, y: f32) -> bool {
    x >= tab.x && x <= tab.right() && y >= tab.y && y <= tab.bottom()
}

/// Computes the final slot index after moving `from` to before/after `target_slot`.
/// Returns `None` when the drop would leave `from` in the exact same position.
pub fn reorder_slot_index(from: usize, target_slot: usize, after: bool) -> Option<usize> {
    let raw = if after { target_slot + 1 } else { target_slot };
    let to = if from < raw { raw - 1 } else { raw };
    (to != from).then_some(to)
}

/// Computes the insertion slot index when dropping an item coming from outside the board (e.g.
/// dragged out of a folder) before/after `target_slot`.
pub fn insert_slot_index(target_slot: usize, after: bool) -> usize {
    if after { target_slot + 1 } else { target_slot }
}
