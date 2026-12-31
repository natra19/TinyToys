//! What changes in `Columns` between two arrangements: one frame of the motion, and which
//! columns Windows draws.

use super::*;

impl View {
    /// Updates which columns in `Columns` mode are currently painted by live DWM thumbnails
    /// (hiding the stand-in plate only on those columns).
    pub(crate) fn set_live_column_apps(&mut self, live: &HashSet<usize>) {
        if self.frame.mode != SwitcherLayout::Columns {
            return;
        }
        self.col_live_apps = live.clone();
        for index in 0..self.columns.row_count() {
            let is_live = live.contains(&index);
            if let Some(mut row) = self.columns.row_data(index)
                && row.preview_live != is_live
            {
                row.preview_live = is_live;
                self.columns.set_row_data(index, row);
            }
        }
    }

    /// Advances `Columns` card, row, tab, and preview geometry to `now` on the single motion
    /// clock and returns the matching thumbnail wishes for that exact frame.
    pub(crate) fn step_columns_motion(&mut self, now: Instant) -> Vec<ColumnWish> {
        let poses = self.column_motion.sample(self.now_ms(now));
        let pose_map: HashMap<usize, ColumnPose> = poses.iter().map(|&p| (p.app, p)).collect();

        for (&app_idx, &pose) in &pose_map {
            if let Some(mut row) = self.columns.row_data(app_idx) {
                row.x = pose.rect.x;
                row.width = pose.rect.width;
                row.preview_x = pose.preview.x - pose.rect.x;
                row.preview_y = pose.preview.y - pose.rect.y;
                row.preview_width = pose.preview.width;
                row.preview_height = pose.preview.height;
                row.preview_opacity = f32::from(pose.preview_opacity) / 255.0;
                self.columns.set_row_data(app_idx, row);
            }
        }

        for (idx, owner) in self.col_item_owner.iter().enumerate() {
            if let Some(app_idx) = owner
                && let Some(&pose) = pose_map.get(app_idx)
                && let Some(mut row) = self.items.row_data(idx)
                && row.shown
            {
                let x = pose.rect.x + 6.0;
                let w = (pose.rect.width - 12.0).max(1.0);
                if (row.x - x).abs() > 0.05 || (row.width - w).abs() > 0.05 {
                    row.x = x;
                    row.width = w;
                    self.items.set_row_data(idx, row);
                }
            }
        }

        if let Some(owner) = self.col_tab_owner
            && let Some(&pose) = pose_map.get(&owner)
        {
            let tx = pose.rect.x + 6.0 + TAB_INDENT_COL;
            let tw = (pose.rect.width - 12.0 - TAB_INDENT_COL).max(1.0);
            for i in 0..self.tabs.row_count() {
                if let Some(mut row) = self.tabs.row_data(i)
                    && ((row.x - tx).abs() > 0.05 || (row.width - tw).abs() > 0.05)
                {
                    row.x = tx;
                    row.width = tw;
                    self.tabs.set_row_data(i, row);
                }
            }
            for i in 0..self.tab_mores.row_count() {
                if let Some(mut row) = self.tab_mores.row_data(i)
                    && ((row.x - tx).abs() > 0.05 || (row.width - tw).abs() > 0.05)
                {
                    row.x = tx;
                    row.width = tw;
                    self.tab_mores.set_row_data(i, row);
                }
            }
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
