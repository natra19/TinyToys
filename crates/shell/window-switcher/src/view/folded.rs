//! Writes the `List` and `Compact` layouts and the preview pane.

use super::*;

impl View {
    pub(super) fn render_folded_mode(
        &mut self,
        ui: &SwitcherWindow,
        picture: &Picture<'_>,
        on_app_line: bool,
    ) -> Option<Wish> {
        let data = ui.global::<SwitcherData<'_>>();
        let folded = picture.layout.folded.as_ref();
        let apps = &picture.session.list().apps;
        let sel_id = picture.session.selected();
        let sel_tab = picture.session.selected_tab();
        let sel_pos = sel_id.and_then(|id| picture.shown.position(id));

        if let Some(f) = folded {
            data.set_child_row_height(f.child_height);
        }

        let mut app_rows = Vec::with_capacity(apps.len());
        let mut app_windows = Vec::with_capacity(apps.len());
        let mut hits = Vec::new();
        let mut sel_rect: Option<(RectF, f32)> = None;
        let row_h = data.get_row_height();
        let child_h = data.get_child_row_height();

        for (app_idx, app) in apps.iter().enumerate() {
            let shown_col = picture.shown.columns.iter().position(|c| c.app == app_idx);
            let placed = shown_col
                .and_then(|c| folded.and_then(|f| f.apps.iter().find(|a| a.col_index == c)));
            let most_recent =
                shown_col.and_then(|c| picture.shown.columns[c].windows.first().copied());
            app_windows.push(most_recent);

            let icon_set = self.icons.get(&app.identity);
            let row_pic = icon_set.map(|p| &p.row);
            let mut row = self.fold_apps.row_data(app_idx).unwrap_or_default();
            row.has_icon = row_pic.is_some();
            row.icon = row_pic.map(|p| p.icon.clone()).unwrap_or_default();
            row.shadow = row_pic.map(|p| p.shadow.clone()).unwrap_or_default();
            row.id = Default::default();
            row.digit = Default::default();
            row.badge = Default::default();
            row.tab_badge = Default::default();
            row.more_label = Default::default();
            row.selected = false;
            row.unfolded = false;

            if let (Some(c_idx), Some(abox)) = (shown_col, placed)
                && abox.rect.height > 0.0
            {
                let col_windows = &picture.shown.columns[c_idx].windows;
                let count = col_windows.len();
                row.count = count as i32;
                row.shown = true;
                row.unfolded = abox.unfolded;
                row.x = abox.rect.x;
                row.y = abox.rect.y;
                row.width = abox.rect.width;
                if c_idx < DIGITS {
                    row.digit = (c_idx + 1).to_string().into();
                }
                let first_win = col_windows
                    .first()
                    .and_then(|&id| picture.session.list().window(id))
                    .map(|(_, w)| w);
                if count == 1 {
                    if let Some(w) = first_win {
                        row.name = w.label.as_str().into();
                        row.full_title = w.title.as_str().into();
                        row.accessible = item_name(w, &app.name).into();
                        row.minimized = w.minimized;
                        row.warning = w.elevated || w.hung;
                        if let Some(badge) = picture
                            .session
                            .window_tabs(w.id)
                            .and_then(WindowTabs::badge)
                        {
                            row.tab_badge = badge.into();
                        }
                        if let Some(flat_idx) = picture.flat.iter().position(|&id| id == w.id) {
                            row.id = format!("sw-item-{flat_idx}").into();
                        }
                        if sel_id == Some(w.id) && sel_tab.is_none() {
                            row.selected = true;
                            sel_rect = Some((abox.rect, row_h));
                        }
                    }
                } else {
                    row.name = app.name.as_str().into();
                    row.full_title = app.name.as_str().into();
                    row.accessible = format!("{}, {count} windows", app.name).into();
                    row.id = format!("sw-app-{c_idx}").into();
                    row.badge = count.to_string().into();
                    row.minimized = false;
                    row.warning = false;
                    if sel_pos.is_some_and(|(sc, _)| sc == c_idx)
                        && (!abox.unfolded || on_app_line)
                        && sel_tab.is_none()
                    {
                        row.selected = true;
                        sel_rect = Some((abox.rect, row_h));
                    }
                    let mut last_bottom = abox
                        .children
                        .last()
                        .map(|(_, r)| r.y + r.height)
                        .unwrap_or(0.0);
                    for (_, wt) in &abox.window_tabs {
                        if let Some(last_tb) = wt.rows.last() {
                            last_bottom = last_bottom.max(last_tb.rect.y + last_tb.rect.height);
                        }
                        if let Some((mr, _, _)) = wt.more {
                            last_bottom = last_bottom.max(mr.y + mr.height);
                        }
                    }
                    if last_bottom > 0.0 {
                        row.children_height = (last_bottom - (abox.rect.y + row_h + 4.0)).max(0.0);
                    }
                    if let Some((mr, above, below)) = abox.more {
                        row.more_y = mr.y;
                        row.more_label = format_more(above, below);
                    }
                }
                if let Some(win_id) = most_recent {
                    hits.push(HitTarget {
                        kind: HitKind::Window(win_id),
                        rect: abox.rect,
                    });
                }
            } else {
                row.shown = false;
            }
            app_rows.push(row);
        }
        self.app_windows = app_windows;
        sync(&self.fold_apps, app_rows);

        // Child window rows (for unfolded multi-window apps).
        let mut ids = Vec::with_capacity(picture.session.list().len());
        let mut item_rows = Vec::with_capacity(ids.capacity());
        let mut win_rects: HashMap<isize, RectF> = HashMap::new();
        for (app_idx, app) in apps.iter().enumerate() {
            let parent_row = self.fold_apps.row_data(app_idx).unwrap_or_default();
            let anchor_x = parent_row.x + tt_core::switcher::CHILD_INDENT;
            let anchor_w = (parent_row.width - tt_core::switcher::CHILD_INDENT).max(1.0);
            if app.windows.len() == 1 && parent_row.shown {
                win_rects.insert(
                    app.windows[0].id,
                    RectF {
                        x: parent_row.x,
                        y: parent_row.y,
                        width: parent_row.width,
                        height: row_h,
                    },
                );
            }
            for window in &app.windows {
                let item_idx = ids.len();
                let prev = self.items.row_data(item_idx);
                let mut row = self.item(&app.identity, &app.name, window, false);
                if let Some(badge) = picture
                    .session
                    .window_tabs(window.id)
                    .and_then(WindowTabs::badge)
                {
                    row.tab_badge = badge.into();
                }
                row.x = anchor_x;
                row.width = anchor_w;
                row.y = match prev {
                    Some(p) if p.shown => (p.y - 6.0).max(parent_row.y + row_h * 0.5),
                    _ => parent_row.y + row_h * 0.5,
                };
                row.shown = false;
                row.selected = false;

                if let Some((col_idx, win_idx)) = picture.shown.position(window.id)
                    && let Some(abox) =
                        folded.and_then(|f| f.apps.iter().find(|a| a.col_index == col_idx))
                    && let Some(&(_, rect)) = abox.children.iter().find(|&&(wi, _)| wi == win_idx)
                {
                    if let Some(flat_idx) = picture.flat.iter().position(|&id| id == window.id) {
                        row.id = format!("sw-item-{flat_idx}").into();
                    }
                    row.shown = true;
                    row.x = rect.x;
                    row.y = rect.y;
                    row.width = rect.width;
                    row.selected = !on_app_line && sel_id == Some(window.id) && sel_tab.is_none();
                    win_rects.insert(window.id, rect);
                    if row.selected {
                        sel_rect = Some((rect, child_h));
                    }
                    hits.push(HitTarget {
                        kind: HitKind::Window(window.id),
                        rect,
                    });
                }
                ids.push(window.id);
                item_rows.push(row);
            }
        }

        // Second-level indented tab rows and "+N more" indicators for unfolded windows.
        let mut tab_rows = Vec::new();
        let mut tab_ids = Vec::new();
        let mut tab_mores = Vec::new();
        if let Some(folded_layout) = folded {
            for abox in &folded_layout.apps {
                let Some(shown_col) = picture.shown.columns.get(abox.col_index) else {
                    continue;
                };
                let app_name = picture
                    .session
                    .list()
                    .apps
                    .get(shown_col.app)
                    .map_or("", |a| a.name.as_str());
                for (win_idx, wt) in &abox.window_tabs {
                    let Some(&win_id) = shown_col.windows.get(*win_idx) else {
                        continue;
                    };
                    let Some(all_tabs) = picture.session.window_tabs(win_id) else {
                        continue;
                    };
                    let vis_indices = picture.session.visible_tab_indices(win_id);
                    let anchor_y = win_rects
                        .get(&win_id)
                        .map_or(abox.rect.y + row_h * 0.5, |r| r.y + r.height * 0.5);
                    for tb in &wt.rows {
                        let Some(&tab_idx) = vis_indices.get(tb.tab_index) else {
                            continue;
                        };
                        let Some(tab) = all_tabs.items.get(tab_idx) else {
                            continue;
                        };
                        let selected =
                            !on_app_line && sel_id == Some(win_id) && sel_tab == Some(tab_idx);
                        let key = (win_id, tab_idx);
                        let entered = !self.motion || self.entered_tabs.contains(&key);
                        tab_rows.push(TabView {
                            id: format!("sw-tab-{win_id}-{tab_idx}").into(),
                            title: tab.title.as_str().into(),
                            full_title: tab.title.as_str().into(),
                            name: format!("{}, tab, {app_name}", tab.title).into(),
                            active: tab.active,
                            selected,
                            shown: true,
                            entered,
                            x: tb.rect.x,
                            y: tb.rect.y,
                            anchor_y,
                            width: tb.rect.width,
                        });
                        tab_ids.push(key);
                        if selected {
                            sel_rect = Some((tb.rect, TAB_ROW_HEIGHT));
                        }
                        hits.push(HitTarget {
                            kind: HitKind::Tab {
                                window: win_id,
                                tab: tab_idx,
                            },
                            rect: tb.rect,
                        });
                    }
                    if let Some((mr, above, below)) = wt.more {
                        tab_mores.push(TabMoreView {
                            label: format_more(above, below),
                            x: mr.x,
                            y: mr.y,
                            width: mr.width,
                        });
                    }
                }
            }
        }
        self.tab_ids = tab_ids;
        sync(&self.tabs, tab_rows);
        sync(&self.tab_mores, tab_mores);

        if self.frame.kind == Kind::Single
            && let (Some(id), Some(pane)) = (picture.flat.first().copied(), picture.layout.pane)
        {
            hits.push(HitTarget {
                kind: HitKind::Window(id),
                rect: pane.caption,
            });
        }
        self.ids = ids;
        self.hits = hits;
        sync(&self.items, item_rows);

        // Sliding selection marker.
        data.set_has_selection(sel_rect.is_some());
        if let Some((r, h)) = sel_rect {
            data.set_selection_x(r.x);
            data.set_selection_y(r.y);
            data.set_selection_width(r.width);
            data.set_selection_height(h);
        }

        // Clear unused page/lane labels and render preview pane (List only).
        data.set_page_label(Default::default());
        data.set_cols_more_left(Default::default());
        data.set_cols_more_right(Default::default());
        self.render_pane(ui, picture)
    }

    pub(super) fn render_pane(&self, ui: &SwitcherWindow, picture: &Picture<'_>) -> Option<Wish> {
        let data = ui.global::<SwitcherData<'_>>();
        data.set_lane_line(picture.layout.lane_line.unwrap_or_default());
        let pane = picture.layout.pane;
        data.set_pane_line(pane.and_then(|p| p.line).unwrap_or_default());
        let selected = picture.session.selected();
        let found = selected.and_then(|id| picture.session.list().window(id));
        data.set_has_preview(found.is_some() && pane.is_some());
        let ((app, window), pane) = found.zip(pane)?;
        data.set_caption_x(pane.caption.x);
        data.set_caption_y(pane.caption.y);
        data.set_caption_width(pane.caption.width);
        data.set_caption_app(app.name.as_str().into());
        let mut caption = self.item(&app.identity, &app.name, window, true);
        if self.frame.kind == Kind::Single {
            caption.id = "sw-item-0".into();
            caption.digit = "1".into();
        }
        data.set_caption(caption);
        let preview_pic = self.icons.get(&app.identity).map(|p| &p.preview);
        data.set_preview_has_icon(preview_pic.is_some());
        data.set_preview_icon(preview_pic.map(|p| p.icon.clone()).unwrap_or_default());
        data.set_preview_shadow(preview_pic.map(|p| p.shadow.clone()).unwrap_or_default());
        data.set_preview_x(pane.slot.x);
        data.set_preview_y(pane.slot.y);
        data.set_preview_width(pane.slot.width);
        data.set_preview_height(pane.slot.height);
        data.set_preview_minimized(window.minimized);
        (!window.minimized && window.on_screen).then_some(Wish {
            window: window.id,
            area: pane.slot,
        })
    }
}
