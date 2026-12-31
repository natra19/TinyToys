//! Writes the `Columns` layout and each frame of its motion.

use super::*;

impl View {
    pub(super) fn render_columns_mode(
        &mut self,
        ui: &SwitcherWindow,
        picture: &Picture<'_>,
        now: Instant,
    ) -> Vec<ColumnWish> {
        let data = ui.global::<SwitcherData<'_>>();
        let cl = picture.layout.columns.as_ref();
        let apps = &picture.session.list().apps;
        let sel_id = picture.session.selected();
        let sel_tab = picture.session.selected_tab();
        let sel_pos = sel_id.and_then(|id| picture.shown.position(id));
        let sel_app = sel_pos
            .and_then(|(c, _)| picture.shown.columns.get(c))
            .map(|c| c.app);
        let row_h = data.get_row_height();

        // Update the last-selected window for whichever app currently holds the selection,
        // so slim columns keep showing their last-selected window and the open column keeps
        // its own window during the 80 ms hover dwell on another column.
        if let (Some(app_idx), Some(win_id)) = (sel_app, sel_id) {
            self.app_preview_window.insert(app_idx, win_id);
        }

        // Feed settled column targets into the single-clock motion engine and sample live
        // poses for this frame.
        let mut motion_targets: Vec<ColumnTarget> = Vec::new();
        if let Some(columns_layout) = cl {
            for box_c in &columns_layout.columns {
                if let Some(shown_col) = picture.shown.columns.get(box_c.index) {
                    motion_targets.push(ColumnTarget {
                        app: shown_col.app,
                        rect: box_c.rect,
                        preview: box_c.preview,
                        wide: box_c.wide,
                    });
                }
            }
        }
        let now_ms = self.now_ms(now);
        self.column_motion
            .set_targets(&motion_targets, now_ms, self.motion);
        let poses = self.column_motion.sample(now_ms);
        let pose_map: HashMap<usize, ColumnPose> = poses.iter().map(|&p| (p.app, p)).collect();

        // Render window items using animated column x/width while keeping `target_width`
        // settled so titles never reflow from 1 to 2 lines during motion.
        let mut ids = Vec::with_capacity(picture.session.list().len());
        let mut item_rows = Vec::with_capacity(ids.capacity());
        let mut col_item_owner = Vec::with_capacity(ids.capacity());
        let mut hits = Vec::new();
        let mut sel_rect: Option<RectF> = None;
        let mut win_rects: HashMap<isize, RectF> = HashMap::new();
        for (app_idx, app) in apps.iter().enumerate() {
            for window in &app.windows {
                let mut row = self.item(&app.identity, &app.name, window, false);
                if let Some(badge) = picture
                    .session
                    .window_tabs(window.id)
                    .and_then(WindowTabs::badge)
                {
                    row.tab_badge = badge.into();
                }
                row.selected = sel_id == Some(window.id) && sel_tab.is_none();
                let mut owner = None;
                if let Some((col_idx, row_idx)) = picture.shown.position(window.id)
                    && let Some(cbox) =
                        cl.and_then(|l| l.columns.iter().find(|b| b.index == col_idx))
                    && let Some(&(_, rect)) =
                        cbox.window_rows.iter().find(|&&(ri, _)| ri == row_idx)
                {
                    if let Some(flat_idx) = picture.flat.iter().position(|&id| id == window.id) {
                        row.id = format!("sw-item-{flat_idx}").into();
                        if flat_idx < DIGITS {
                            row.digit = (flat_idx + 1).to_string().into();
                        }
                    }
                    let pose_rect = pose_map.get(&app_idx).map_or(cbox.rect, |p| p.rect);
                    let anim_x = pose_rect.x + 6.0;
                    let anim_w = (pose_rect.width - 12.0).max(1.0);
                    row.shown = true;
                    row.wide = cbox.wide;
                    row.x = anim_x;
                    row.y = rect.y;
                    row.width = anim_w;
                    row.target_width = rect.width;
                    owner = Some(app_idx);
                    win_rects.insert(window.id, rect);
                    hits.push(HitTarget {
                        kind: HitKind::Window(window.id),
                        rect,
                    });
                    if row.selected {
                        sel_rect = Some(rect);
                    }
                }
                ids.push(window.id);
                col_item_owner.push(owner);
                item_rows.push(row);
            }
        }
        self.col_item_owner = col_item_owner;

        // Render tab rows inside the opened wide column (separate groups per window).
        let mut tab_rows = Vec::new();
        let mut tab_ids = Vec::new();
        let mut tab_mores = Vec::new();
        self.col_tab_owner = None;
        if let Some(columns_layout) = cl {
            for cbox in columns_layout.columns.iter().filter(|b| b.wide) {
                let Some(shown_col) = picture.shown.columns.get(cbox.index) else {
                    continue;
                };
                self.col_tab_owner = Some(shown_col.app);
                let pose_rect = pose_map.get(&shown_col.app).map_or(cbox.rect, |p| p.rect);
                let anim_tx = pose_rect.x + 6.0 + TAB_INDENT_COL;
                let anim_tw = (pose_rect.width - 12.0 - TAB_INDENT_COL).max(1.0);
                let app_name = picture
                    .session
                    .list()
                    .apps
                    .get(shown_col.app)
                    .map_or("", |a| a.name.as_str());
                for (row_idx, wt) in &cbox.window_tabs {
                    let Some(&win_id) = shown_col.windows.get(*row_idx) else {
                        continue;
                    };
                    let Some(all_tabs) = picture.session.window_tabs(win_id) else {
                        continue;
                    };
                    let vis_indices = picture.session.visible_tab_indices(win_id);
                    let anchor_y = win_rects
                        .get(&win_id)
                        .map_or(cbox.rect.y + data.get_cols_rows_top(), |r| {
                            r.y + r.height * 0.5
                        });
                    for tb in &wt.rows {
                        let Some(&tab_idx) = vis_indices.get(tb.tab_index) else {
                            continue;
                        };
                        let Some(tab) = all_tabs.items.get(tab_idx) else {
                            continue;
                        };
                        let selected = sel_id == Some(win_id) && sel_tab == Some(tab_idx);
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
                            x: anim_tx,
                            y: tb.rect.y,
                            anchor_y,
                            width: anim_tw,
                        });
                        tab_ids.push(key);
                        if selected {
                            sel_rect = Some(tb.rect);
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
                            x: anim_tx,
                            y: mr.y,
                            width: anim_tw,
                        });
                    }
                }
            }
        }
        self.tab_ids = tab_ids;
        sync(&self.tabs, tab_rows);
        sync(&self.tab_mores, tab_mores);

        // Keep one ColumnView entry per app in `list.apps` driven by `ColumnMotion`.
        let default_slim = self
            .frame
            .columns
            .map_or(140.0, |c| if c.slim > 0.0 { c.slim } else { c.wide });
        let mut col_rows = Vec::with_capacity(apps.len());
        let mut col_hits = Vec::new();
        let mut col_preview_targets = HashMap::new();
        let mut col_windows_shown = HashMap::new();
        let mut wide_preview_info: Option<(&tt_core::switcher::App, &Window, RectF)> = None;

        for (app_idx, app) in apps.iter().enumerate() {
            let shown_col = picture.shown.columns.iter().position(|c| c.app == app_idx);
            let placed =
                shown_col.and_then(|c| cl.and_then(|l| l.columns.iter().find(|b| b.index == c)));
            let icon_set = self.icons.get(&app.identity);
            let mut row = self.columns.row_data(app_idx).unwrap_or_default();
            if row.selection_height <= 0.0 {
                row.selection_x = 6.0;
                row.selection_height = row_h;
            }
            row.name = app.name.as_str().into();
            row.hue = i32::from(app.hue);
            row.has_icon = icon_set.is_some();
            row.icon = icon_set.map(|p| p.row.icon.clone()).unwrap_or_default();
            row.shadow = icon_set.map(|p| p.row.shadow.clone()).unwrap_or_default();
            row.preview_icon = icon_set.map(|p| p.preview.icon.clone()).unwrap_or_default();
            row.preview_shadow = icon_set
                .map(|p| p.preview.shadow.clone())
                .unwrap_or_default();
            row.id = Default::default();
            row.more_label = Default::default();

            if let (Some(c_idx), Some(box_c)) = (shown_col, placed) {
                let col_windows = &picture.shown.columns[c_idx].windows;
                // Window pictured in this column: last selected window in this app (so the
                // open column shows its active window, keeps it during an 80 ms hover dwell
                // on another column, and slim columns show their last-selected or most recent).
                let target_win_id = self
                    .app_preview_window
                    .get(&app_idx)
                    .copied()
                    .filter(|id| col_windows.contains(id))
                    .or_else(|| col_windows.first().copied());
                if let Some(id) = target_win_id {
                    col_windows_shown.insert(app_idx, id);
                }
                let target_win = target_win_id.and_then(|id| picture.session.list().window(id));
                let eligible = target_win
                    .filter(|(_, w)| !w.minimized && w.on_screen)
                    .map(|(_, w)| w.id);
                col_preview_targets.insert(app_idx, eligible);

                let pose = pose_map.get(&app_idx).copied().unwrap_or(ColumnPose {
                    app: app_idx,
                    rect: box_c.rect,
                    preview: box_c.preview,
                    preview_opacity: 255,
                });

                row.id = format!("sw-app-{c_idx}").into();
                row.shown = true;
                row.wide = box_c.wide;
                row.x = pose.rect.x;
                row.y = pose.rect.y;
                row.width = pose.rect.width;
                row.height = pose.rect.height;
                row.preview_x = pose.preview.x - pose.rect.x;
                row.preview_y = pose.preview.y - pose.rect.y;
                row.preview_width = pose.preview.width;
                row.preview_height = pose.preview.height;
                row.preview_opacity = f32::from(pose.preview_opacity) / 255.0;
                row.preview_live = eligible.is_some() && self.col_live_apps.contains(&app_idx);
                row.preview_minimized = target_win.is_some_and(|(_, w)| w.minimized);
                if !box_c.wide {
                    row.slim_width = box_c.rect.width;
                } else if row.slim_width <= 0.0 {
                    row.slim_width = default_slim.min(box_c.rect.width);
                }
                if box_c.wide
                    && let Some((a, w)) = target_win
                {
                    wide_preview_info = Some((a, w, pose.preview));
                }
                if sel_app == Some(app_idx)
                    && let Some(r) = sel_rect
                {
                    row.has_selection = true;
                    row.marker_slide = self.prev_sel_app == Some(app_idx);
                    row.selection_x = r.x - box_c.rect.x;
                    row.selection_y = r.y - box_c.rect.y;
                    row.selection_width = r.width;
                    row.selection_height = r.height;
                } else {
                    row.has_selection = false;
                    row.marker_slide = false;
                }
                row.more_label = format_more(box_c.hidden_above, box_c.hidden_below);
                // An open column, and the one holding the selection, answer on their header
                // only: the gaps between their rows must select nothing.
                let header_only = box_c.wide || sel_app == Some(app_idx);
                let header = self.frame.columns.map_or(0.0, |m| m.preview_top);
                if let Some(&most_recent) = col_windows.first() {
                    col_hits.push(HitTarget {
                        kind: HitKind::Window(most_recent),
                        rect: RectF {
                            height: if header_only {
                                header
                            } else {
                                box_c.rect.height
                            },
                            ..box_c.rect
                        },
                    });
                }
            } else {
                row.shown = false;
                row.wide = false;
                row.preview_live = false;
                row.has_selection = false;
                row.marker_slide = false;
            }
            col_rows.push(row);
        }
        self.col_preview_targets = col_preview_targets;
        self.col_windows = col_windows_shown;
        self.prev_sel_app = sel_app;
        sync(&self.columns, col_rows);

        // Row and tab hits take precedence; hovering a column's header/preview selects its
        // most recent window.
        hits.extend(col_hits);
        self.ids = ids;
        self.hits = hits;
        sync(&self.items, item_rows);

        // Clear top-level selection marker (Columns renders per-column markers inside ColumnCard).
        data.set_has_selection(false);

        // Sideways column paging indicators.
        let (more_left, more_right) = cl.map_or((0, 0), |l| (l.more_left, l.more_right));
        data.set_cols_more_left(if more_left > 0 {
            format!("\u{2039} {more_left} more").into()
        } else {
            Default::default()
        });
        data.set_cols_more_right(if more_right > 0 {
            format!("{more_right} more \u{203a}").into()
        } else {
            Default::default()
        });

        data.set_has_preview(wide_preview_info.is_some());
        if let Some((app, window, area)) = wide_preview_info {
            let preview_pic = self.icons.get(&app.identity).map(|p| &p.preview);
            data.set_preview_has_icon(preview_pic.is_some());
            data.set_preview_icon(preview_pic.map(|p| p.icon.clone()).unwrap_or_default());
            data.set_preview_shadow(preview_pic.map(|p| p.shadow.clone()).unwrap_or_default());
            data.set_preview_x(area.x);
            data.set_preview_y(area.y);
            data.set_preview_width(area.width);
            data.set_preview_height(area.height);
            data.set_preview_minimized(window.minimized);
        }

        poses
            .into_iter()
            .map(|pose| ColumnWish {
                app: pose.app,
                window: self.col_preview_targets.get(&pose.app).copied().flatten(),
                area: pose.preview,
                opacity: pose.preview_opacity,
            })
            .collect()
    }
}
