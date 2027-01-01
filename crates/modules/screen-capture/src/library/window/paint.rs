//! From the state to the window: the grid is laid out, and only what is in view is built.

use slint::{ComponentHandle, Model};

use super::Inner;
use crate::library::items;
use crate::library::layout::{Layout, RowKind};
use crate::library::worker::{Key, Wanted};
use crate::record::text;
use crate::ui::{LibraryHeading, LibraryTile};

/// Thumbnails are asked for in steps, so that a small resize asks for none again.
const STEP: u32 = 64;

/// Replaces what differs, so that the elements of unchanged rows stay as they are.
fn update<T: Clone + PartialEq + 'static>(model: &slint::VecModel<T>, rows: Vec<T>) {
    let kept = rows.len();
    for (at, row) in rows.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(at, row),
            None => model.push(row),
        }
    }
    while model.row_count() > kept {
        model.remove(model.row_count() - 1);
    }
}

impl Inner {
    /// What is shown, or the width it has, changed.
    pub(crate) fn relayout(&self) {
        {
            let mut state = self.state.borrow_mut();
            let shown = items::matching(&state.items, state.tab, &state.query);
            let groups = items::groups(&state.items, &shown, state.today);
            let counts: Vec<usize> = groups.iter().map(|(_, count)| *count).collect();
            state.layout = Layout::new(self.ui.get_grid_width(), &counts);
            state.headings = groups.into_iter().map(|(name, _)| name).collect();
            state.shown = shown;
        }
        self.paint();
    }

    /// The scroll position in pixels from the top.
    pub(super) fn scroll(&self) -> f32 {
        let most = (self.state.borrow().layout.height - self.ui.get_grid_height()).max(0.0);
        (-self.ui.get_scroll_y()).clamp(0.0, most)
    }

    /// Builds the headings and tiles in view and asks for the thumbnails they lack.
    pub(crate) fn paint(&self) {
        let scroll = self.scroll();
        let view = self.ui.get_grid_height();
        let scale = self.ui.window().scale_factor();
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        let layout = &state.layout;
        let side = ((layout.tile_width * scale).ceil() as u32).div_ceil(STEP) * STEP;
        let (mut tiles, mut headings) = (Vec::new(), Vec::new());
        // in view first, then the row before and after
        let (mut first, mut later) = (Vec::new(), Vec::new());
        for row in &layout.rows[layout.visible(scroll, view)] {
            let in_view = row.top + row.height > scroll && row.top < scroll + view;
            let (start, len) = match row.kind {
                RowKind::Heading(group) => {
                    headings.push(LibraryHeading {
                        y: row.top,
                        text: state.headings[group].as_str().into(),
                    });
                    continue;
                }
                RowKind::Tiles { start, len } => (start, len),
            };
            for index in start..start + len {
                let item = &state.items[state.shown[index]];
                let key = Key {
                    path: item.path.clone(),
                    modified: item.modified,
                    bytes: item.bytes,
                };
                let known = state.cache.get(&key);
                if !item.away && known.is_none_or(|known| known.side != side) {
                    let wanted = Wanted {
                        key: key.clone(),
                        side,
                        video: item.kind == items::Kind::Video,
                    };
                    if in_view {
                        first.push(wanted);
                    } else {
                        later.push(wanted);
                    }
                }
                let image = known.and_then(|known| known.image.clone());
                let length = known.and_then(|known| known.length);
                tiles.push(LibraryTile {
                    index: index as i32,
                    x: layout.x(index - start),
                    y: row.top,
                    name: item.name.as_str().into(),
                    meta: items::meta(item).into(),
                    badge: match item.kind {
                        items::Kind::Picture => "".into(),
                        items::Kind::Gif => "GIF".into(),
                        items::Kind::Video => length.map(text::length).unwrap_or_default().into(),
                    },
                    video: item.kind == items::Kind::Video,
                    // no thumbnail can be made of it
                    plain: item.away || known.is_some_and(|known| known.image.is_none()),
                    picture: image.unwrap_or_default(),
                    selected: state.selection.contains(&item.path),
                    cursor: state.cursor.as_deref() == Some(item.path.as_path()),
                    renaming: state.renaming.as_deref() == Some(item.path.as_path()),
                });
            }
        }
        first.append(&mut later);
        let shown = if !state.loaded {
            "loading"
        } else if state.items.is_empty() {
            if state.unreadable > 0 && state.unreadable == state.folder_count {
                "unreadable"
            } else {
                "empty"
            }
        } else if state.shown.is_empty() {
            if state.query.trim().is_empty() {
                "empty"
            } else {
                "no-result"
            }
        } else {
            "ready"
        };
        let warning = if state.unreadable > 0 && shown != "unreadable" {
            "One of the folders can\u{2019}t be read."
        } else {
            ""
        };
        let selected = state.selection.len();
        let ui = &self.ui;
        ui.set_state(shown.into());
        ui.set_warning(warning.into());
        ui.set_selected(selected as i32);
        ui.set_selected_text(slint::format!("{selected} selected"));
        ui.set_tile_width(state.layout.tile_width);
        ui.set_plate_height(state.layout.plate_height);
        ui.set_tile_height(state.layout.tile_height);
        ui.set_total_height(state.layout.height);
        update(&self.headings, headings);
        update(&self.tiles, tiles);
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.want(first);
        }
    }
}
