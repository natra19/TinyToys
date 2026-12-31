//! What each event does in each state.

use std::time::Instant;

use crate::hotkey::Modifiers;

use super::{Arrow, Effect, Event, FOCUS_BOUND, FOCUS_RETRY, Mode, Open, PAINT_DELAY, Session};
use super::{SwitchFailure, text};

impl Session {
    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match (self.mode, event) {
            (Mode::Closed, _) => {}
            (Mode::Switching(_), Event::Switched) => self.close(&mut effects),
            (Mode::Switching(id), Event::SwitchFailed(failure)) => {
                self.switch_failed(id, failure, &mut effects);
            }
            // Activating the target takes our focus: nothing else counts meanwhile.
            (Mode::Switching(_), _) => {}
            (_, Event::FocusGained { held, now }) => {
                self.focus_gained(held, now, &mut effects);
            }
            (_, Event::FocusMissing { now }) => self.focus_missing(now, &mut effects),
            (_, Event::Escape) => self.cancel(&mut effects),
            (_, Event::Clicked(id)) => {
                if self.list.window(id).is_some() {
                    self.switch_to(id, &mut effects);
                }
            }
            (_, Event::ClickedTab { window, tab }) => {
                if self.list.window(window).is_some()
                    && self
                        .window_tabs(window)
                        .is_some_and(|t| tab < t.items.len())
                {
                    self.switch_to_tab(window, tab, &mut effects);
                }
            }
            (_, Event::Hotkey(open)) => self.hotkey(open, &mut effects),
            (Mode::Pending, Event::PaintDelayElapsed) => {}
            (Mode::Held, Event::PaintDelayElapsed) => self.paint(&mut effects),
            // Not focused yet: keys and focus loss cannot be meant for us.
            (Mode::Pending, _) => {}
            (Mode::Held, event) => self.held(event, &mut effects),
            (Mode::Search, event) => self.search(event, &mut effects),
        }
        effects
    }

    fn focus_gained(&mut self, held: Modifiers, now: Instant, effects: &mut Vec<Effect>) {
        let first = !self.focused;
        self.focused = true;
        self.reclaiming = false;
        if !first || self.mode != Mode::Pending {
            return;
        }
        if !self.any_required(held) {
            self.release(effects);
            return;
        }
        self.mode = Mode::Held;
        if !self.painted {
            // What is left of the delay, counted from the key press.
            let wait = PAINT_DELAY.saturating_sub(now.saturating_duration_since(self.pressed_at));
            effects.push(Effect::StartPaintTimer(wait));
        }
    }

    fn focus_missing(&mut self, now: Instant, effects: &mut Vec<Effect>) {
        // One try after a failed switch: a window without the keyboard must not stay.
        if self.reclaiming {
            self.close(effects);
            return;
        }
        if self.focused {
            return;
        }
        if now.saturating_duration_since(self.pressed_at) < FOCUS_BOUND {
            effects.push(Effect::RetryFocus(FOCUS_RETRY));
        } else {
            effects.push(Effect::CouldNotOpen);
            self.close(effects);
        }
    }

    fn any_required(&self, held: Modifiers) -> bool {
        [Modifiers::CTRL, Modifiers::WIN, Modifiers::ALT]
            .into_iter()
            .any(|m| self.required.contains(m) && held.contains(m))
    }

    /// The modifiers are up in hold mode: switch, or close when there is nothing.
    fn release(&mut self, effects: &mut Vec<Effect>) {
        match (self.selected, self.selected_tab) {
            (Some(window), Some(tab)) => self.switch_to_tab(window, tab, effects),
            (Some(id), None) => self.switch_to(id, effects),
            (None, _) => self.cancel(effects),
        }
    }

    fn hotkey(&mut self, open: Open, effects: &mut Vec<Effect>) {
        match (self.mode, open) {
            (Mode::Search, Open::Pinned) => {}
            (_, Open::Pinned) => self.pin(effects),
            (mode, open) => {
                if mode != Mode::Search {
                    self.paint(effects);
                }
                self.step(open == Open::Backward, effects);
            }
        }
    }

    fn step(&mut self, back: bool, effects: &mut Vec<Effect>) {
        self.column_return = None;
        let was_folded = self.on_app_line;
        let had_tab = self.selected_tab.is_some();
        self.on_app_line = false;
        self.selected_tab = None;
        let next = self.selected.and_then(|id| self.view().step(id, back));
        if next.is_some() && (next != self.selected || was_folded || had_tab) {
            self.selected = next;
            self.message = None;
            effects.push(Effect::Refresh);
        }
    }

    fn arrow(&mut self, arrow: Arrow, effects: &mut Vec<Effect>) {
        let view = self.view();
        if self.fold_apps && self.query.is_empty() {
            self.folded_arrow(&view, arrow, effects);
            return;
        }
        if self.fold_apps && !self.query.is_empty() {
            self.search_folded_arrow(&view, arrow, effects);
            return;
        }
        if self.wrap_columns {
            match arrow {
                Arrow::Right => {
                    if self.selected_tab.is_none()
                        && let Some(id) = self.selected
                        && let Some(tab) = self.entry_tab(id)
                    {
                        self.column_return = None;
                        self.selected_tab = Some(tab);
                        self.message = None;
                        effects.push(Effect::Refresh);
                        return;
                    }
                    self.selected_tab = None;
                    let next = self.column_step_wrap(&view, false);
                    self.select(next, effects);
                }
                Arrow::Left => {
                    if self.selected_tab.is_some() {
                        self.selected_tab = None;
                        self.message = None;
                        effects.push(Effect::Refresh);
                        return;
                    }
                    let next = self.column_step_wrap(&view, true);
                    self.select(next, effects);
                }
                Arrow::Up | Arrow::Down => {
                    self.column_return = None;
                    self.column_vertical_step_with_tabs(&view, arrow == Arrow::Up, effects);
                }
            }
            return;
        }
        self.column_return = None;
        let next = self.selected.and_then(|id| match self.grid_cols {
            Some(cols) => match arrow {
                Arrow::Left | Arrow::Right => view.step(id, arrow == Arrow::Left),
                Arrow::Up | Arrow::Down => super::super::layout::grid::vertical_step(
                    &view.flat(),
                    id,
                    cols,
                    arrow == Arrow::Up,
                ),
            },
            None => match arrow {
                Arrow::Left | Arrow::Right => view.column_step(id, arrow == Arrow::Left),
                Arrow::Up | Arrow::Down => view.row_step(id, arrow == Arrow::Up),
            },
        });
        self.select(next, effects);
    }

    /// Arrow navigation in `List` / `Compact` while searching (folding is off, matching tabs
    /// appear under their window).
    fn search_folded_arrow(
        &mut self,
        view: &super::super::list::View,
        arrow: Arrow,
        effects: &mut Vec<Effect>,
    ) {
        let Some(id) = self.selected else {
            return;
        };
        match arrow {
            Arrow::Right => {
                if self.selected_tab.is_none()
                    && let Some(tab) = self.entry_tab(id)
                {
                    self.selected_tab = Some(tab);
                    self.message = None;
                    effects.push(Effect::Refresh);
                }
            }
            Arrow::Left => {
                if self.selected_tab.is_some() {
                    self.selected_tab = None;
                    self.message = None;
                    effects.push(Effect::Refresh);
                }
            }
            Arrow::Down => {
                let tabs = self.visible_tab_indices(id);
                if let Some(cur) = self.selected_tab {
                    if let Some(pos) = tabs.iter().position(|&t| t == cur)
                        && let Some(&next_tab) = tabs.get(pos + 1)
                    {
                        self.selected_tab = Some(next_tab);
                        self.message = None;
                        effects.push(Effect::Refresh);
                        return;
                    }
                } else if let Some(&first_tab) = tabs.first() {
                    self.selected_tab = Some(first_tab);
                    self.message = None;
                    effects.push(Effect::Refresh);
                    return;
                }
                let next = view.step(id, false);
                self.select(next, effects);
            }
            Arrow::Up => {
                let tabs = self.visible_tab_indices(id);
                if let Some(cur) = self.selected_tab {
                    if let Some(pos) = tabs.iter().position(|&t| t == cur)
                        && pos > 0
                    {
                        self.selected_tab = Some(tabs[pos - 1]);
                    } else {
                        self.selected_tab = None;
                    }
                    self.message = None;
                    effects.push(Effect::Refresh);
                    return;
                }
                if let Some(prev) = view.step(id, true) {
                    let prev_tabs = self.visible_tab_indices(prev);
                    self.selected = Some(prev);
                    self.selected_tab = prev_tabs.last().copied();
                    self.message = None;
                    effects.push(Effect::Refresh);
                }
            }
        }
    }

    /// Arrow navigation in folded `List` / `Compact` (while not searching):
    /// - Down / Up step every visible row, tabs included (unfolding the next app and folding
    ///   the one left); when currently folded on an app line, skip to the neighbouring app.
    /// - Left goes back from a tab row to its window row, or folds a multi-window app back to
    ///   its app line.
    /// - Right unfolds a folded multi-window app, or on a window row enters its tabs.
    fn folded_arrow(
        &mut self,
        view: &super::super::list::View,
        arrow: Arrow,
        effects: &mut Vec<Effect>,
    ) {
        let Some(id) = self.selected else {
            return;
        };
        let Some((col, _row)) = view.position(id) else {
            return;
        };
        let n = view.columns.len();
        if n == 0 {
            return;
        }
        match arrow {
            Arrow::Left => {
                if self.selected_tab.is_some() {
                    self.selected_tab = None;
                    self.message = None;
                    effects.push(Effect::Refresh);
                    return;
                }
                if view.columns[col].windows.len() >= 2 && !self.on_app_line {
                    self.on_app_line = true;
                    self.selected = view.columns[col].windows.first().copied();
                    self.message = None;
                    effects.push(Effect::Refresh);
                }
            }
            Arrow::Right => {
                if view.columns[col].windows.len() >= 2 && self.on_app_line {
                    self.on_app_line = false;
                    self.selected = view.columns[col].windows.first().copied();
                    self.selected_tab = None;
                    self.message = None;
                    effects.push(Effect::Refresh);
                    return;
                }
                if self.selected_tab.is_none()
                    && let Some(tab) = self.entry_tab(id)
                {
                    self.selected_tab = Some(tab);
                    self.message = None;
                    effects.push(Effect::Refresh);
                }
            }
            Arrow::Down | Arrow::Up => {
                let up = arrow == Arrow::Up;
                if self.on_app_line {
                    let next_col = if up { (col + n - 1) % n } else { (col + 1) % n };
                    let windows = &view.columns[next_col].windows;
                    let target = if up { windows.last() } else { windows.first() }.copied();
                    self.on_app_line = false;
                    self.selected_tab = None;
                    if let Some(target) = target {
                        self.selected = Some(target);
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                    return;
                }
                let tabs = self.visible_tab_indices(id);
                if !up {
                    if let Some(cur) = self.selected_tab {
                        if let Some(pos) = tabs.iter().position(|&t| t == cur)
                            && let Some(&next_tab) = tabs.get(pos + 1)
                        {
                            self.selected_tab = Some(next_tab);
                            self.message = None;
                            effects.push(Effect::Refresh);
                            return;
                        }
                    } else if let Some(&first_tab) = tabs.first() {
                        self.selected_tab = Some(first_tab);
                        self.message = None;
                        effects.push(Effect::Refresh);
                        return;
                    }
                    let next = view.step(id, false);
                    self.select(next, effects);
                } else {
                    if let Some(cur) = self.selected_tab {
                        if let Some(pos) = tabs.iter().position(|&t| t == cur)
                            && pos > 0
                        {
                            self.selected_tab = Some(tabs[pos - 1]);
                        } else {
                            self.selected_tab = None;
                        }
                        self.message = None;
                        effects.push(Effect::Refresh);
                        return;
                    }
                    if let Some(prev) = view.step(id, true) {
                        let prev_tabs = self.visible_tab_indices(prev);
                        self.selected = Some(prev);
                        self.selected_tab = prev_tabs.last().copied();
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                }
            }
        }
    }

    /// Vertical stepping in 1- or 2-row `Columns`, walking every visible row including tabs.
    fn column_vertical_step_with_tabs(
        &mut self,
        view: &super::super::list::View,
        up: bool,
        effects: &mut Vec<Effect>,
    ) {
        let Some(id) = self.selected else {
            return;
        };
        let Some((cur_col, _)) = view.position(id) else {
            return;
        };
        let tabs = self.visible_tab_indices(id);
        if !up {
            if let Some(cur) = self.selected_tab {
                if let Some(pos) = tabs.iter().position(|&t| t == cur)
                    && let Some(&next_tab) = tabs.get(pos + 1)
                {
                    self.selected_tab = Some(next_tab);
                    self.message = None;
                    effects.push(Effect::Refresh);
                    return;
                }
            } else if let Some(&first_tab) = tabs.first() {
                self.selected_tab = Some(first_tab);
                self.message = None;
                effects.push(Effect::Refresh);
                return;
            }
            let next = self.column_vertical_step(view, false);
            self.select(next, effects);
        } else {
            if let Some(cur) = self.selected_tab {
                if let Some(pos) = tabs.iter().position(|&t| t == cur)
                    && pos > 0
                {
                    self.selected_tab = Some(tabs[pos - 1]);
                } else {
                    self.selected_tab = None;
                }
                self.message = None;
                effects.push(Effect::Refresh);
                return;
            }
            if let Some(prev) = self.column_vertical_step(view, true) {
                let same_col = view.position(prev).is_some_and(|(c, _)| c == cur_col);
                let prev_tabs = if same_col {
                    self.visible_tab_indices(prev)
                } else {
                    Vec::new()
                };
                self.selected = Some(prev);
                self.selected_tab = prev_tabs.last().copied();
                self.message = None;
                effects.push(Effect::Refresh);
            }
        }
    }

    /// Vertical stepping in 1- or 2-row `Columns`: Down past the last row of an upper-row
    /// column moves to the column below it; Up likewise; at the outer ends it wraps.
    fn column_vertical_step(&self, view: &super::super::list::View, up: bool) -> Option<isize> {
        let id = self.selected?;
        let (col, row) = view.position(id)?;
        let windows = &view.columns[col].windows;
        if !up && row + 1 < windows.len() {
            return windows.get(row + 1).copied();
        }
        if up && row > 0 {
            return windows.get(row - 1).copied();
        }
        let (first_col, top_count, bottom_count) = self.column_bands;
        if bottom_count == 0 || top_count == 0 {
            // Single row of columns: wrap within the column.
            return if up { windows.last() } else { windows.first() }.copied();
        }
        let in_top = col >= first_col && col < first_col + top_count;
        let in_bottom = col >= first_col + top_count && col < first_col + top_count + bottom_count;
        let target_col = if in_top {
            let local = col - first_col;
            first_col + top_count + local.min(bottom_count - 1)
        } else if in_bottom {
            let local = col - (first_col + top_count);
            first_col + local.min(top_count - 1)
        } else {
            col
        };
        let target_windows = &view.columns.get(target_col)?.windows;
        if up {
            target_windows.last().copied()
        } else {
            target_windows.first().copied()
        }
    }

    /// Wrapping Left/Right in `Columns`: picks the row nearest in height, and returns to
    /// the exact row left behind when stepping back at once.
    fn column_step_wrap(&mut self, view: &super::super::list::View, back: bool) -> Option<isize> {
        let id = self.selected?;
        let (col, row) = view.position(id)?;
        let n = view.columns.len();
        if n <= 1 {
            return Some(id);
        }
        let next_col = if back {
            (col + n - 1) % n
        } else {
            (col + 1) % n
        };
        let target_windows = &view.columns[next_col].windows;
        let (target_row, next_visual) = match self.column_return {
            Some(ret) if ret.from.0 == next_col => (
                ret.from.1.min(target_windows.len().saturating_sub(1)),
                ret.visual_row,
            ),
            Some(ret) => (
                ret.visual_row.min(target_windows.len().saturating_sub(1)),
                ret.visual_row,
            ),
            None => {
                let visual = row.saturating_sub(self.column_first_row);
                (visual.min(target_windows.len().saturating_sub(1)), visual)
            }
        };
        self.column_return = Some(super::ColumnReturn {
            from: (col, row),
            visual_row: next_visual,
        });
        target_windows.get(target_row).copied()
    }

    fn digit(&mut self, digit: u8, effects: &mut Vec<Effect>) {
        let view = self.view();
        let target = if self.fold_apps {
            usize::from(digit)
                .checked_sub(1)
                .filter(|_| digit <= 9)
                .and_then(|idx| view.columns.get(idx))
                .and_then(|col| col.windows.first().copied())
        } else {
            view.digit(digit)
        };
        if let Some(id) = target {
            self.switch_to(id, effects);
        }
    }

    fn held(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Arrow(arrow) => {
                self.paint(effects);
                self.arrow(arrow, effects);
            }
            Event::ModifierReleased {
                still_held,
                synthetic: false,
            } if !self.any_required(still_held) => self.release(effects),
            Event::Digit { digit, .. } => self.digit(digit, effects),
            Event::Letter(text) => {
                self.pin(effects);
                self.set_query(text, effects);
            }
            Event::LeftCtrlPressed { altgr: false } | Event::SearchClicked => self.pin(effects),
            Event::Enter { composing: false } => match (self.selected, self.selected_tab) {
                (Some(window), Some(tab)) => self.switch_to_tab(window, tab, effects),
                (Some(id), None) => self.switch_to(id, effects),
                (None, _) => {}
            },
            Event::Hovered(id) if self.painted => {
                if self.view().flat().contains(&id) {
                    self.column_return = None;
                    let was_folded = self.on_app_line;
                    let had_tab = self.selected_tab.is_some();
                    self.on_app_line = false;
                    self.selected_tab = None;
                    if Some(id) != self.selected || was_folded || had_tab {
                        self.selected = Some(id);
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                }
            }
            Event::HoveredTab { window, tab } if self.painted => {
                if self.view().flat().contains(&window)
                    && self.visible_tab_indices(window).contains(&tab)
                {
                    self.column_return = None;
                    self.on_app_line = false;
                    if self.selected != Some(window) || self.selected_tab != Some(tab) {
                        self.selected = Some(window);
                        self.selected_tab = Some(tab);
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                }
            }
            Event::FocusLost => self.close(effects),
            _ => {}
        }
    }

    fn search(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Arrow(arrow) => self.arrow(arrow, effects),
            Event::Tab { back } => self.step(back, effects),
            Event::Digit { digit, alt: true } => self.digit(digit, effects),
            Event::Letter(text) => {
                let query = format!("{}{text}", self.query);
                self.set_query(query, effects);
            }
            Event::Backspace => {
                let mut query = self.query.clone();
                query.pop();
                self.set_query(query, effects);
            }
            Event::QueryChanged(query) => self.set_query(query, effects),
            Event::Enter { composing: false } => match (self.selected, self.selected_tab) {
                (Some(window), Some(tab)) => self.switch_to_tab(window, tab, effects),
                (Some(id), None) => self.switch_to(id, effects),
                (None, _) => {}
            },
            Event::Hovered(id) if self.painted => {
                if self.view().flat().contains(&id) {
                    self.column_return = None;
                    let was_folded = self.on_app_line;
                    let had_tab = self.selected_tab.is_some();
                    self.on_app_line = false;
                    self.selected_tab = None;
                    if Some(id) != self.selected || was_folded || had_tab {
                        self.selected = Some(id);
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                }
            }
            Event::HoveredTab { window, tab } if self.painted => {
                if self.view().flat().contains(&window)
                    && self.visible_tab_indices(window).contains(&tab)
                {
                    self.column_return = None;
                    self.on_app_line = false;
                    if self.selected != Some(window) || self.selected_tab != Some(tab) {
                        self.selected = Some(window);
                        self.selected_tab = Some(tab);
                        self.message = None;
                        effects.push(Effect::Refresh);
                    }
                }
            }
            Event::FocusLost => self.close(effects),
            _ => {}
        }
    }

    fn switch_failed(&mut self, id: isize, failure: SwitchFailure, effects: &mut Vec<Effect>) {
        let title = self.list.window(id).map(|(_, w)| w.title.clone());
        let message = match failure {
            SwitchFailure::Closed => {
                self.remove(id);
                text::closed_window(title.as_deref().unwrap_or_default())
            }
            SwitchFailure::NotResponding => text::NOT_RESPONDING.to_owned(),
            SwitchFailure::Elevated => text::RUNS_AS_ADMINISTRATOR.to_owned(),
            SwitchFailure::Other => text::SWITCH_FAILED.to_owned(),
        };
        // Our window takes the focus back, so losing it later closes again.
        self.focused = true;
        self.reclaiming = true;
        self.paint(effects);
        self.mode = Mode::Search;
        self.message = Some(message);
        effects.extend([Effect::TakeFocus, Effect::FocusSearch, Effect::Refresh]);
    }

    /// Drops a closed window and selects its neighbour in the shown list.
    fn remove(&mut self, id: isize) {
        self.column_return = None;
        self.tabs.remove(&id);
        let at = self.view().flat().iter().position(|&w| w == id);
        self.list.remove(id);
        let flat = self.view().flat();
        if self.selected == Some(id) || self.selected.is_none() {
            self.selected = flat
                .get(at.unwrap_or(0).min(flat.len().saturating_sub(1)))
                .copied();
            self.selected_tab = None;
        }
    }
}
