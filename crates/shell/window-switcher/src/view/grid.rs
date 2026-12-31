//! Writes the `Thumbnails` layout.

use super::*;

impl View {
    /// Updates which thumbnail cards currently have a live DWM thumbnail painted over them.
    pub(crate) fn set_live_thumbnails(&mut self, live: &HashSet<isize>) {
        if self.frame.mode != SwitcherLayout::Thumbnails {
            return;
        }
        for (index, &id) in self.ids.iter().enumerate() {
            let is_live = live.contains(&id);
            if let Some(mut row) = self.items.row_data(index)
                && row.thumb_live != is_live
            {
                row.thumb_live = is_live;
                self.items.set_row_data(index, row);
            }
        }
    }

    pub(super) fn render_thumbnails_items(&mut self, picture: &Picture<'_>) -> Vec<Wish> {
        let mut ids = Vec::with_capacity(picture.session.list().len());
        let mut rows = Vec::with_capacity(ids.capacity());
        let mut hits = Vec::with_capacity(picture.layout.rows.len());
        let mut wishes = Vec::new();
        for app in &picture.session.list().apps {
            for window in &app.windows {
                let mut row = self.item(&app.identity, &app.name, window, false);
                row.selected = picture.session.selected() == Some(window.id);
                if let Some(placed) = place_thumbnail_item(&mut row, picture, window.id) {
                    hits.push(HitTarget {
                        kind: HitKind::Window(window.id),
                        rect: placed.rect,
                    });
                    if let Some(slot) = placed.slot
                        && !window.minimized
                        && window.on_screen
                    {
                        wishes.push(Wish {
                            window: window.id,
                            area: slot,
                        });
                    }
                }
                ids.push(window.id);
                rows.push(row);
            }
        }
        // Preserve `thumb_live` across selection renders so cards do not flash stand-ins.
        for (index, row) in rows.iter_mut().enumerate() {
            if let Some(prev) = self.items.row_data(index)
                && self.ids.get(index) == ids.get(index)
            {
                row.thumb_live = prev.thumb_live && row.shown;
            }
        }
        self.ids = ids;
        self.tab_ids.clear();
        self.hits = hits;
        sync(&self.items, rows);
        sync(&self.tabs, Vec::new());
        sync(&self.tab_mores, Vec::new());
        sync(&self.groups, Vec::new());
        wishes
    }

    pub(super) fn render_page_label(&self, ui: &SwitcherWindow, picture: &Picture<'_>) {
        let label = match picture.layout.page {
            Some(info) if info.more > 0 => {
                format!(
                    "Page {} of {} · {} more",
                    info.page + 1,
                    info.pages,
                    info.more
                )
            }
            Some(info) => format!("Page {} of {}", info.page + 1, info.pages),
            None => String::new(),
        };
        ui.global::<SwitcherData<'_>>().set_page_label(label.into());
    }
}

fn place_thumbnail_item(
    row: &mut ItemView,
    picture: &Picture<'_>,
    window: isize,
) -> Option<tt_core::switcher::Row> {
    let flat = picture.flat.iter().position(|&id| id == window)?;
    let placed = flat
        .checked_sub(picture.layout.first)
        .and_then(|i| picture.layout.rows.get(i))
        .copied()?;
    row.id = format!("sw-item-{flat}").into();
    if flat < DIGITS {
        row.digit = (flat + 1).to_string().into();
    }
    row.shown = true;
    row.x = placed.rect.x;
    row.y = placed.rect.y;
    row.width = placed.rect.width;
    Some(placed)
}
