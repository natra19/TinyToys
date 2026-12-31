//! One pass over the session: arranges the layout and writes it out.

use super::*;

impl View {
    /// Returns where live DWM thumbnails should go (empty for Compact, at most 1 for List,
    /// one per visible column for Columns on the single motion clock, one per visible
    /// eligible card for Thumbnails).
    pub(crate) fn render(
        &mut self,
        ui: &SwitcherWindow,
        session: &Session,
        now: Instant,
    ) -> RenderWishes {
        let shown = session.view();
        let counts: Vec<usize> = shown.columns.iter().map(|c| c.windows.len()).collect();
        let searching = !session.query().is_empty();
        let tab_counts: Vec<Vec<usize>> = shown
            .columns
            .iter()
            .map(|c| {
                c.windows
                    .iter()
                    .map(|&id| session.visible_tab_indices(id).len())
                    .collect()
            })
            .collect();
        let sel_pos = session.selected().and_then(|id| shown.position(id));
        let sel_tab_pos = session
            .selected()
            .zip(session.selected_tab())
            .and_then(|(w, t)| {
                session
                    .visible_tab_indices(w)
                    .iter()
                    .position(|&idx| idx == t)
            });
        let flat = shown.flat();
        match self.frame.mode {
            SwitcherLayout::Columns => {
                let open_col = self
                    .open_app
                    .and_then(|app_idx| shown.columns.iter().position(|c| c.app == app_idx))
                    .or(sel_pos.map(|(c, _)| c));
                if let Some(col) = open_col {
                    self.open_app = shown.columns.get(col).map(|c| c.app);
                }
                self.follow_open_tabs(session, &shown, false);
                let layout = self.frame.arrange_columns_with_tabs(
                    &counts,
                    &tab_counts,
                    searching,
                    sel_pos,
                    sel_tab_pos,
                    &self.open_positions(&shown),
                    open_col,
                    self.pointer_driven,
                    &mut self.scroll,
                );
                if let Some(cl) = layout.columns.as_ref() {
                    self.wide_first_row = cl
                        .columns
                        .iter()
                        .find(|c| c.wide)
                        .map_or(0, |c| c.first_row);
                    self.column_bands = (cl.first_column, cl.top_count, cl.bottom_count);
                } else {
                    self.wide_first_row = 0;
                    self.column_bands = (0, 0, 0);
                }
                let picture = Picture {
                    session,
                    flat,
                    shown,
                    layout,
                };
                self.render_header(ui, session);
                RenderWishes::Columns(self.render_columns_mode(ui, &picture, now))
            }
            SwitcherLayout::List | SwitcherLayout::Compact => {
                let unfolded_cols: Vec<usize> = self
                    .unfolded_apps
                    .iter()
                    .filter_map(|&app_idx| shown.columns.iter().position(|c| c.app == app_idx))
                    .collect();
                let on_app_line = session.on_app_line()
                    || (!searching
                        && sel_pos.is_some_and(|(col, _)| !unfolded_cols.contains(&col)));
                self.follow_open_tabs(session, &shown, on_app_line);
                let layout = self.frame.arrange_folded_with_tabs(
                    &counts,
                    &tab_counts,
                    &unfolded_cols,
                    searching,
                    sel_pos,
                    sel_tab_pos,
                    &self.open_positions(&shown),
                    on_app_line,
                    self.pin_scroll,
                    &mut self.scroll,
                );
                let picture = Picture {
                    session,
                    flat,
                    shown,
                    layout,
                };
                self.render_header(ui, session);
                RenderWishes::SingleOrGrid(
                    self.render_folded_mode(ui, &picture, on_app_line)
                        .into_iter()
                        .collect(),
                )
            }
            SwitcherLayout::Thumbnails => {
                let at = session
                    .selected()
                    .and_then(|id| flat.iter().position(|&other| other == id));
                let layout = self.frame.arrange(&counts, at, &mut self.scroll);
                let picture = Picture {
                    session,
                    flat,
                    shown,
                    layout,
                };
                self.render_header(ui, session);
                let grid_wishes = self.render_thumbnails_items(&picture);
                self.render_page_label(ui, &picture);
                RenderWishes::SingleOrGrid(grid_wishes)
            }
        }
    }
}
