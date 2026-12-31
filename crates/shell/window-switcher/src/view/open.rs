//! Which column, group and tab list are open, and what that moves.

use super::*;

/// `List` and `Compact`: the marker is on the line of a folded app. An app of one window has
/// no line of its own, only that window's row.
pub(super) fn on_app_line(
    session: &Session,
    counts: &[usize],
    selected: Option<(usize, usize)>,
    unfolded: &[usize],
) -> bool {
    session.on_app_line()
        || (session.query().is_empty()
            && selected.is_some_and(|(col, _)| counts[col] >= 2 && !unfolded.contains(&col)))
}

impl View {
    pub(crate) fn set_pointer_driven(&mut self, pointer: bool) {
        self.pointer_driven = pointer;
    }

    pub(super) fn follow_open_tabs(&mut self, session: &Session, shown: &Shown, on_app_line: bool) {
        let selected = session.selected().filter(|_| !on_app_line);
        if !self.pointer_driven {
            self.open_tabs = selected.into_iter().collect();
            return;
        }
        let Some((id, at)) = selected.and_then(|id| Some((id, shown.position(id)?))) else {
            return;
        };
        let columns = self.frame.mode == SwitcherLayout::Columns;
        // a slim column that has not opened yet leaves the open one as it is
        let waiting = columns && shown.columns.get(at.0).map(|c| c.app) != self.open_app;
        if waiting || self.open_tabs.contains(&id) {
            return;
        }
        // those above the pointer stay open; closing one would move the row under it
        self.open_tabs.retain(|&other| {
            shown
                .position(other)
                .is_some_and(|p| p < at && (!columns || p.0 == at.0))
        });
        self.open_tabs.push(id);
    }

    pub(super) fn open_positions(&self, shown: &Shown) -> Vec<(usize, usize)> {
        self.open_tabs
            .iter()
            .filter_map(|&id| shown.position(id))
            .collect()
    }

    pub(crate) fn is_app_unfolded(&self, app_idx: usize) -> bool {
        self.unfolded_apps.contains(&app_idx)
    }

    /// Keyboard navigation in `List` / `Compact`: only the current app is unfolded (unless
    /// folded back to its app line with `Left`), and normal scrolling resumes.
    pub(crate) fn set_only_unfolded(&mut self, app: Option<usize>) {
        self.pin_scroll = false;
        self.unfolded_apps.clear();
        if let Some(app) = app {
            self.unfolded_apps.push(app);
        }
    }

    /// Hover unfold in `List` / `Compact`: groups ABOVE `target_app` keep their unfolded
    /// height so the line under a resting pointer never moves; groups below may fold.
    pub(crate) fn hover_unfold_app(&mut self, target_app: usize, shown: &Shown) {
        self.pin_scroll = true;
        let Some(target_pos) = shown.columns.iter().position(|c| c.app == target_app) else {
            return;
        };
        self.unfolded_apps.retain(|&app_idx| {
            shown
                .columns
                .iter()
                .position(|c| c.app == app_idx)
                .is_some_and(|pos| pos < target_pos)
        });
        if shown.columns[target_pos].windows.len() >= 2 && !self.unfolded_apps.contains(&target_app)
        {
            self.unfolded_apps.push(target_app);
        }
    }

    /// Hover moved onto an already-unfolded app or its child row: keep groups above it fixed
    /// and fold any groups below it.
    pub(crate) fn hover_keep_above(&mut self, target_app: usize, shown: &Shown) {
        self.pin_scroll = true;
        let Some(target_pos) = shown.columns.iter().position(|c| c.app == target_app) else {
            return;
        };
        self.unfolded_apps.retain(|&app_idx| {
            shown
                .columns
                .iter()
                .position(|c| c.app == app_idx)
                .is_some_and(|pos| pos <= target_pos)
        });
    }

    /// Predicts without mutating `View` whether applying `new_tabs` for `window` would move
    /// `anchor` (the row currently under a resting pointer) by more than 0.5 logical px.
    pub(crate) fn would_move_anchor(
        &self,
        session: &Session,
        window: isize,
        new_tabs: &WindowTabs,
        anchor: (HitKind, RectF),
    ) -> bool {
        if new_tabs.items.len() < 2 {
            return false;
        }
        let shown = session.view();
        let counts: Vec<usize> = shown.columns.iter().map(|c| c.windows.len()).collect();
        let searching = !session.query().is_empty();
        let tab_counts: Vec<Vec<usize>> = shown
            .columns
            .iter()
            .map(|c| {
                c.windows
                    .iter()
                    .map(|&id| {
                        if id == window {
                            matching_tabs(new_tabs, session.query()).len()
                        } else {
                            session.visible_tab_indices(id).len()
                        }
                    })
                    .collect()
            })
            .collect();
        let sel_pos = session.selected().and_then(|id| shown.position(id));
        let sel_tab_pos = session
            .selected()
            .zip(session.selected_tab())
            .and_then(|(w, t)| {
                let vis = if w == window {
                    matching_tabs(new_tabs, session.query())
                } else {
                    session.visible_tab_indices(w)
                };
                vis.iter().position(|&idx| idx == t)
            });
        let mut scroll_copy = self.scroll;
        let layout = match self.frame.mode {
            SwitcherLayout::Columns => {
                let open_col = self
                    .open_app
                    .and_then(|app_idx| shown.columns.iter().position(|c| c.app == app_idx))
                    .or(sel_pos.map(|(c, _)| c));
                self.frame.arrange_columns_with_tabs(
                    &counts,
                    &tab_counts,
                    searching,
                    sel_pos,
                    sel_tab_pos,
                    &self.open_positions(&shown),
                    open_col,
                    true,
                    &mut scroll_copy,
                )
            }
            SwitcherLayout::List | SwitcherLayout::Compact => {
                let unfolded_cols: Vec<usize> = self
                    .unfolded_apps
                    .iter()
                    .filter_map(|&app_idx| shown.columns.iter().position(|c| c.app == app_idx))
                    .collect();
                let on_app_line = on_app_line(session, &counts, sel_pos, &unfolded_cols);
                self.frame.arrange_folded_with_tabs(
                    &counts,
                    &tab_counts,
                    &unfolded_cols,
                    searching,
                    sel_pos,
                    sel_tab_pos,
                    &self.open_positions(&shown),
                    on_app_line,
                    true,
                    &mut scroll_copy,
                )
            }
            SwitcherLayout::Thumbnails => {
                let _ = tab_counts.len();
                return false;
            }
        };

        let found_rect = match (self.frame.mode, anchor.0) {
            (SwitcherLayout::Columns, HitKind::Window(win_id)) => {
                shown.position(win_id).and_then(|(c, r)| {
                    layout
                        .columns
                        .as_ref()?
                        .columns
                        .iter()
                        .find(|b| b.index == c)
                        .and_then(|b| {
                            b.window_rows
                                .iter()
                                .find(|&&(ri, _)| ri == r)
                                .map(|&(_, rect)| rect)
                                .or_else(|| {
                                    // Column header hit maps to first window; check column card rect too.
                                    (shown.columns[c].windows.first() == Some(&win_id))
                                        .then_some(b.rect)
                                })
                        })
                })
            }
            (
                SwitcherLayout::Columns,
                HitKind::Tab {
                    window: win_id,
                    tab,
                },
            ) => shown.position(win_id).and_then(|(c, r)| {
                let vis = if win_id == window {
                    matching_tabs(new_tabs, session.query())
                } else {
                    session.visible_tab_indices(win_id)
                };
                let tab_pos = vis.iter().position(|&t| t == tab)?;
                layout
                    .columns
                    .as_ref()?
                    .columns
                    .iter()
                    .find(|b| b.index == c)?
                    .window_tabs
                    .iter()
                    .find(|(ri, _)| *ri == r)?
                    .1
                    .rows
                    .iter()
                    .find(|tb| tb.tab_index == tab_pos)
                    .map(|tb| tb.rect)
            }),
            (SwitcherLayout::List | SwitcherLayout::Compact, HitKind::Window(win_id)) => {
                shown.position(win_id).and_then(|(c, r)| {
                    let abox = layout
                        .folded
                        .as_ref()?
                        .apps
                        .iter()
                        .find(|a| a.col_index == c)?;
                    if abox.count == 1 && r == 0 {
                        (abox.rect.height > 0.0).then_some(abox.rect)
                    } else {
                        abox.children
                            .iter()
                            .find(|&&(wi, _)| wi == r)
                            .map(|&(_, rect)| rect)
                            .or_else(|| (r == 0 && abox.rect.height > 0.0).then_some(abox.rect))
                    }
                })
            }
            (
                SwitcherLayout::List | SwitcherLayout::Compact,
                HitKind::Tab {
                    window: win_id,
                    tab,
                },
            ) => shown.position(win_id).and_then(|(c, r)| {
                let vis = if win_id == window {
                    matching_tabs(new_tabs, session.query())
                } else {
                    session.visible_tab_indices(win_id)
                };
                let tab_pos = vis.iter().position(|&t| t == tab)?;
                layout
                    .folded
                    .as_ref()?
                    .apps
                    .iter()
                    .find(|a| a.col_index == c)?
                    .window_tabs
                    .iter()
                    .find(|(wi, _)| *wi == r)?
                    .1
                    .rows
                    .iter()
                    .find(|tb| tb.tab_index == tab_pos)
                    .map(|tb| tb.rect)
            }),
            (SwitcherLayout::Thumbnails, _) => return false,
        };

        let Some(new_r) = found_rect else {
            return true;
        };
        (new_r.x - anchor.1.x).abs() > 0.5 || (new_r.y - anchor.1.y).abs() > 0.5
    }
}
