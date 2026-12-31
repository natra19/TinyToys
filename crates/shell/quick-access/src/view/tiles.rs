//! The tiles of the board and of the open folder, and the mark of the selection.

use slint::ComponentHandle;
use tt_core::quick_access::text::{self, ItemState};
use tt_core::quick_access::{BoardSlot, ItemRef, Rect};

use super::{Cache, MINI_ICON, View, hue, icon_px, picture, set_rows, small};
use crate::state::{Sel, Source, State, Subject};
use crate::ui::{FolderData, Icons, Qa, QuickWindow, TileData};

impl View {
    pub(super) fn render_tiles(&self, ui: &QuickWindow, state: &State, icons: &Cache, scale: f32) {
        let qa = ui.global::<Qa>();
        let glyphs = ui.global::<Icons>();
        let listing = state.listing();
        qa.set_tiled(!listing);
        qa.set_searching(state.filtering());
        qa.set_view(state.tab as i32);
        let placed = if listing {
            Default::default()
        } else {
            state.tiles()
        };
        qa.set_board_height(placed.height);
        let lifted = state
            .drag
            .as_ref()
            .filter(|d| !d.cancelled)
            .map(|d| &d.source);
        let metrics = state.metrics();
        let columns = placed.columns.max(1);
        let tiles: Vec<TileData> = placed
            .tiles
            .iter()
            .enumerate()
            .map(|(n, (slot, rect))| {
                let mut data = match slot {
                    BoardSlot::Pin(at) => pin_tile(&glyphs, state, *at, icons, scale),
                    BoardSlot::Folder(g) => folder_tile(&glyphs, state, *g, icons, scale),
                };
                place(&mut data, *rect);
                // the name box lies where the label was
                if named(state, *slot) {
                    data.name = Default::default();
                }
                data.order = small(n / columns);
                data.selected = state.selected == Some(Sel::Slot(*slot)) && state.open.is_none();
                data.lifted = lifted == Some(&Source::Tile(*slot));
                data
            })
            .collect();
        let panel = state.panel();
        let members: Vec<TileData> = panel.as_ref().map_or_else(Vec::new, |(group, layout)| {
            let places = layout.tiles.iter().enumerate();
            places
                .map(|(i, rect)| {
                    let at = ItemRef::new(*group, i);
                    let mut data = pin_tile(&glyphs, state, at, icons, scale);
                    place(&mut data, *rect);
                    data.selected = state.open.is_some() && state.selected == Some(Sel::pin(at));
                    data.lifted = lifted == Some(&Source::Member(at));
                    data
                })
                .collect()
        });
        // the one highlight that slides
        let mark = if state.dragging() {
            None
        } else if state.open.is_some() {
            members.iter().find(|tile| tile.selected)
        } else {
            tiles.iter().find(|tile| tile.selected)
        };
        qa.set_mark_shown(mark.is_some());
        if let Some(tile) = mark {
            qa.set_mark_x(tile.x);
            qa.set_mark_y(tile.y);
            qa.set_mark_w(tile.w);
            qa.set_mark_h(metrics.row);
            if state.open.is_some() {
                qa.set_mark_h(tile.h);
            }
        }
        let folder = panel.map_or_else(FolderData::default, |(group, layout)| {
            let entry = &state.board().groups[group];
            FolderData {
                there: true,
                shown: state.open == Some(group),
                x: layout.panel.x,
                y: layout.panel.y,
                w: layout.panel.width,
                h: layout.panel.height,
                name: entry.name.as_str().into(),
                count: small(entry.items.len()),
                hue: hue(entry.color),
                content: layout.content_h,
                group: small(group),
            }
        });
        qa.set_folder(folder);
        set_rows(&self.tiles, tiles);
        set_rows(&self.members, members);
    }
}

fn named(state: &State, slot: BoardSlot) -> bool {
    let subject = state.rename.map(|naming| naming.subject);
    match slot {
        BoardSlot::Pin(at) => subject == Some(Subject::Item(at)),
        BoardSlot::Folder(g) => state.open.is_none() && subject == Some(Subject::Group(g)),
    }
}

fn place(data: &mut TileData, rect: Rect) {
    (data.x, data.y, data.w, data.h) = (rect.x, rect.y, rect.width, rect.height);
}

fn pin_tile(glyphs: &Icons<'_>, state: &State, at: ItemRef, icons: &Cache, scale: f32) -> TileData {
    let Some(item) = state.item(at) else {
        return TileData::default();
    };
    let group = &state.board().groups[at.group];
    let kind = state.item_state(item);
    let side = icon_px(state.metrics().icon, scale);
    let (icon, shadow, colorize) = picture(glyphs, state, &item.target, icons, side);
    let (badge, warn) = match kind {
        ItemState::ToolOff => ("Off", false),
        ItemState::Missing => ("Missing", true),
        ItemState::Normal | ItemState::Running => ("", false),
    };
    TileData {
        name: item.display_name().into(),
        id: format!("qa-item-{}-{}", at.group, at.item).into(),
        accessible: text::accessible_name(item.display_name(), &group.name, kind).into(),
        icon,
        shadow,
        colorize,
        badge: badge.into(),
        warn,
        dim: kind == ItemState::ToolOff,
        running: kind == ItemState::Running,
        ..TileData::default()
    }
}

fn folder_tile(glyphs: &Icons<'_>, state: &State, g: usize, icons: &Cache, scale: f32) -> TileData {
    let group = &state.board().groups[g];
    let running = group
        .items
        .iter()
        .any(|item| state.item_state(item) == ItemState::Running);
    let side = icon_px(MINI_ICON, scale);
    let mut minis = group.items.iter().take(4).map(|item| {
        let (image, _, ours) = picture(glyphs, state, &item.target, icons, side);
        (image, ours)
    });
    let (mini_a, ink_a) = minis.next().unwrap_or_default();
    let (mini_b, ink_b) = minis.next().unwrap_or_default();
    let (mini_c, ink_c) = minis.next().unwrap_or_default();
    let (mini_d, ink_d) = minis.next().unwrap_or_default();
    TileData {
        name: group.name.as_str().into(),
        id: format!("qa-group-{g}").into(),
        accessible: text::folder_accessible_name(&group.name, group.items.len(), running).into(),
        folder: true,
        hue: hue(group.color),
        running,
        mini_a,
        mini_b,
        mini_c,
        mini_d,
        ink_a,
        ink_b,
        ink_c,
        ink_d,
        minis: small(group.items.len().min(4)),
        ..TileData::default()
    }
}
