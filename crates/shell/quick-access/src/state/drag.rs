//! A pointer drag: what is dragged, where it would land, and dropping it.

use tt_core::quick_access::text;
use tt_core::quick_access::{
    BoardSlot, DropTarget, FolderDrop, Item, ItemRef, Rect, Target, TileHit, hit_board,
    hit_folder_panel, insert_slot_index, reorder_slot_index,
};

use super::{Naming, Sel, State, Subject};

/// The Pinned tab, in popup coordinates, as `popup.slint` places it.
pub(crate) const PINNED_TAB: Rect = Rect {
    x: 20.0,
    y: 84.0,
    width: 72.0,
    height: 34.0,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A tile of the board.
    Tile(BoardSlot),
    /// A member of the open folder.
    Member(ItemRef),
    /// An installed app of a list.
    App(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drop {
    None,
    Board(DropTarget),
    Folder(FolderDrop),
    Pinned,
}

#[derive(Clone, Debug)]
pub(crate) struct Drag {
    pub source: Source,
    /// The pointer, in popup coordinates.
    pub x: f32,
    pub y: f32,
    pub drop: Drop,
    /// Esc was pressed: the button is still down but nothing follows it.
    pub cancelled: bool,
}

impl State {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| !drag.cancelled)
    }

    /// The pointer moved with `source`. `scroll` and `inner` are how far the board and the
    /// folder are scrolled (positive).
    pub(crate) fn drag_to(&mut self, source: Source, x: f32, y: f32, scroll: f32, inner: f32) {
        if self.drag.is_none() {
            self.rename = None;
            self.menu = None;
            self.pairing = None;
            self.drag = Some(Drag {
                source: source.clone(),
                x,
                y,
                drop: Drop::None,
                cancelled: false,
            });
        }
        if !self.dragging() {
            return;
        }
        let drop = self.resolve(x, y, scroll, inner);
        // leaving the folder's edge closes it, and the drag goes on over the board
        if drop == Drop::Folder(FolderDrop::OutsidePanel) {
            self.close_folder();
            let drop = self.resolve(x, y, scroll, inner);
            self.set_drop(x, y, drop);
        } else {
            self.set_drop(x, y, drop);
        }
    }

    fn set_drop(&mut self, x: f32, y: f32, drop: Drop) {
        if let Some(drag) = &mut self.drag {
            (drag.x, drag.y, drag.drop) = (x, y, drop);
        }
    }

    fn resolve(&self, x: f32, y: f32, scroll: f32, inner: f32) -> Drop {
        let Some(drag) = &self.drag else {
            return Drop::None;
        };
        let over_pinned = tt_core::quick_access::hit_pinned_tab(PINNED_TAB, x, y);
        match &drag.source {
            Source::App(_) => {
                return if over_pinned {
                    Drop::Pinned
                } else {
                    Drop::None
                };
            }
            Source::Member(at) if self.open == Some(at.group) => {
                let Some((_, layout)) = self.panel() else {
                    return Drop::None;
                };
                // the members start under the heading of the panel
                let (left, top) = (layout.panel.x + 12.0, layout.panel.y + 54.0 - inner);
                let tiles: Vec<Rect> = layout
                    .tiles
                    .iter()
                    .map(|r| Rect::new(r.x + left, r.y + top, r.width, r.height))
                    .collect();
                return Drop::Folder(hit_folder_panel(layout.panel, &tiles, x, y, at.item));
            }
            Source::Member(_) if over_pinned => return Drop::Pinned,
            _ => {}
        }
        if self.listing() {
            return Drop::None;
        }
        let tiles = self.tiles();
        let (left, top) = (self.metrics().side, self.board_y() - scroll);
        if y < self.board_y() {
            return Drop::None;
        }
        let hits: Vec<TileHit> = tiles
            .tiles
            .iter()
            .enumerate()
            .map(|(slot, (kind, rect))| TileHit {
                slot,
                is_folder: matches!(kind, BoardSlot::Folder(_)),
                rect: *rect,
            })
            .collect();
        let (source_slot, is_folder) = match &drag.source {
            Source::Tile(slot) => (
                tiles.tiles.iter().position(|(s, _)| s == slot),
                matches!(slot, BoardSlot::Folder(_)),
            ),
            _ => (None, false),
        };
        // the folder a member came out of does not take it back by its centre
        let own = match &drag.source {
            Source::Member(at) => tiles
                .tiles
                .iter()
                .position(|(s, _)| *s == BoardSlot::Folder(at.group)),
            _ => None,
        };
        let target = hit_board(&hits, x - left, y - top, source_slot, is_folder);
        match target {
            DropTarget::AddToFolder { slot } if Some(slot) == own => Drop::None,
            DropTarget::None => Drop::None,
            target => Drop::Board(target),
        }
    }

    /// The name of the tile in `slot`.
    fn slot_name(&self, slot: usize) -> String {
        match self.board().slots().get(slot) {
            Some(BoardSlot::Pin(at)) => self
                .item(*at)
                .map_or_else(String::new, |item| item.display_name().to_owned()),
            Some(BoardSlot::Folder(g)) => self.board().groups[*g].name.clone(),
            None => String::new(),
        }
    }

    /// What a release here would do, for the status beside the views.
    pub(crate) fn drag_status(&self) -> String {
        let Some(drag) = self.drag.as_ref().filter(|drag| !drag.cancelled) else {
            return String::new();
        };
        match drag.drop {
            Drop::Pinned => text::PIN_TO_PINNED.to_owned(),
            Drop::Board(DropTarget::GroupWith { slot }) => {
                text::release_to_group(&self.slot_name(slot))
            }
            Drop::Board(DropTarget::AddToFolder { slot }) => {
                text::add_to_folder(&self.slot_name(slot))
            }
            Drop::Board(DropTarget::InsertBefore { slot, .. }) => {
                text::move_before(&self.slot_name(slot))
            }
            Drop::Board(DropTarget::InsertAfter { slot, .. }) => {
                text::move_after(&self.slot_name(slot))
            }
            _ => text::DRAG_PROMPT.to_owned(),
        }
    }

    /// Esc during a drag.
    pub(crate) fn cancel_drag(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.cancelled = true;
            drag.drop = Drop::None;
        }
    }

    /// The button is up. The message of the change, if one was made.
    pub(crate) fn drop_drag(&mut self) -> Option<String> {
        let drag = self.drag.take().filter(|drag| !drag.cancelled)?;
        let slots = self.board().slots();
        let position = |slot: BoardSlot| slots.iter().position(|s| *s == slot);
        match (drag.source, drag.drop) {
            (Source::App(id), Drop::Pinned) => self.pin_app(&id),
            (Source::Member(at), Drop::Pinned) => self.move_out(at, None),
            (Source::Member(at), Drop::Folder(drop)) => {
                let (index, after) = match drop {
                    FolderDrop::InsertBefore { index, .. } => (index, false),
                    FolderDrop::InsertAfter { index, .. } => (index, true),
                    _ => return None,
                };
                let to = reorder_slot_index(at.item, index, after)?;
                let to = self.editor.reorder_in_folder(at.group, at.item, to)?;
                self.selected = Some(Sel::pin(to));
                Some(String::new())
            }
            (Source::Tile(BoardSlot::Pin(from)), Drop::Board(DropTarget::GroupWith { slot })) => {
                self.group_into(slot, from)
            }
            (Source::Member(from), Drop::Board(DropTarget::GroupWith { slot })) => {
                self.group_into(slot, from)
            }
            (Source::Tile(BoardSlot::Pin(from)), Drop::Board(DropTarget::AddToFolder { slot }))
            | (Source::Member(from), Drop::Board(DropTarget::AddToFolder { slot })) => {
                let BoardSlot::Folder(group) = *slots.get(slot)? else {
                    return None;
                };
                self.add_to(from, group)
            }
            (source, Drop::Board(target)) => {
                let (slot, after) = match target {
                    DropTarget::InsertBefore { slot, .. } => (slot, false),
                    DropTarget::InsertAfter { slot, .. } => (slot, true),
                    _ => return None,
                };
                match source {
                    Source::Tile(tile) => {
                        let from = position(tile)?;
                        let to = reorder_slot_index(from, slot, after)?;
                        if !self.editor.move_slot(from, to) {
                            return None;
                        }
                        self.selected = self.board().slots().get(to).copied().map(Sel::Slot);
                        Some(String::new())
                    }
                    Source::Member(at) => self.move_out(at, Some(insert_slot_index(slot, after))),
                    Source::App(_) => None,
                }
            }
            _ => None,
        }
    }

    /// Groups `source` with the pin in `slot` and asks for the folder's name.
    pub(crate) fn group_into(&mut self, slot: usize, source: ItemRef) -> Option<String> {
        let BoardSlot::Pin(target) = *self.board().slots().get(slot)? else {
            return None;
        };
        let grouped = self.editor.group_pins(target, source)?;
        self.open = None;
        self.selected = Some(Sel::folder(grouped.folder));
        self.rename = Some(Naming {
            subject: Subject::Group(grouped.folder),
            initial: true,
        });
        Some(text::group_created().to_owned())
    }

    pub(crate) fn add_to(&mut self, source: ItemRef, group: usize) -> Option<String> {
        let at = self.editor.add_to_folder(source, group)?;
        self.open = None;
        self.selected = Some(Sel::folder(at.group));
        Some(text::moved_to(&self.board().groups[at.group].name))
    }

    pub(crate) fn move_out(&mut self, at: ItemRef, slot: Option<usize>) -> Option<String> {
        let to = self.editor.move_out_of_folder(at, slot)?;
        self.open = None;
        self.selected = Some(Sel::pin(to));
        Some(text::moved_to(&self.board().groups[to.group].name))
    }

    pub(crate) fn pin_app(&mut self, app_id: &str) -> Option<String> {
        let name = self.app_name(app_id);
        let item = Item::new(Target::App(app_id.to_owned()), Some(name));
        self.editor
            .pin_item(None, item)
            .ok()
            .map(|added| added.message)
    }
}
