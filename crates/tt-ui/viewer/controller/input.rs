//! Keys, the mouse and go to line.

use slint::SharedString;
use slint::platform::Key;

use super::select::Motion;
use super::{Pos, ROW_HEIGHT, Viewer, call};
use crate::viewer::document::Side;
use crate::viewer::source::{Layout, Row};
use crate::viewer::view::GUTTER;

fn is(text: &str, key: Key) -> bool {
    SharedString::from(key) == text
}

fn motion_of(text: &str, ctrl: bool, page: isize) -> Option<Motion> {
    let motions = [
        (Key::LeftArrow, Motion::Left, Motion::Left),
        (Key::RightArrow, Motion::Right, Motion::Right),
        (Key::UpArrow, Motion::Lines(-1), Motion::Lines(-1)),
        (Key::DownArrow, Motion::Lines(1), Motion::Lines(1)),
        (Key::PageUp, Motion::Lines(-page), Motion::Lines(-page)),
        (Key::PageDown, Motion::Lines(page), Motion::Lines(page)),
        (Key::Home, Motion::RowStart, Motion::Top),
        (Key::End, Motion::RowEnd, Motion::Bottom),
    ];
    motions
        .into_iter()
        .find(|m| is(text, m.0))
        .map(|m| if ctrl { m.2 } else { m.1 })
}

impl Viewer {
    pub(super) fn key(&self, text: &str, shift: bool, ctrl: bool) -> bool {
        let (layout, page) = {
            let state = self.0.state.borrow();
            let Some(shown) = &state.shown else {
                return false;
            };
            (shown.content.rows.layout(), state.page())
        };
        if is(text, Key::Escape) {
            return self.escape();
        }
        if is(text, Key::Return) && !ctrl {
            let row = self.selected_row();
            self.toggle(row);
            return true;
        }
        if ctrl {
            match text.to_lowercase().as_str() {
                "g" if layout != Layout::Tree => {
                    self.0.state.borrow_mut().go_to_line = true;
                    self.publish();
                    return true;
                }
                // the tree's copy actions are the window's
                "a" if layout != Layout::Tree => {
                    self.0.state.borrow_mut().select_all();
                    self.moved();
                    return true;
                }
                "c" if layout != Layout::Tree && !shift => {
                    let copied = self.0.state.borrow().selected_text();
                    if let Some(copied) = copied {
                        call(&self.0.copy, copied);
                    }
                    return true;
                }
                _ => {}
            }
        }
        let page = page.saturating_sub(1).max(1) as isize;
        let Some(motion) = motion_of(text, ctrl, page) else {
            return false;
        };
        match (layout, motion) {
            (Layout::Tree, Motion::Left) => self.tree_left(),
            (Layout::Tree, Motion::Right) => self.tree_right(),
            (Layout::Tree, motion) => self.go(motion, false),
            (_, motion) => self.go(motion, shift),
        }
        true
    }

    fn go(&self, motion: Motion, extend: bool) {
        {
            let mut state = self.0.state.borrow_mut();
            let tree = state
                .shown
                .as_ref()
                .is_some_and(|s| s.content.rows.layout() == Layout::Tree);
            let motion = match motion {
                // a tree has no columns: Home and End are the first and last node
                Motion::RowStart if tree => Motion::Top,
                Motion::RowEnd if tree => Motion::Bottom,
                other => other,
            };
            if tree {
                state.tree_move(motion);
            } else {
                state.motion(motion, extend);
            }
            let visual = state.visual_of(
                state.caret.row,
                state.side,
                state.caret.byte,
                state.upstream,
            );
            state.show_row(visual);
        }
        self.moved();
    }

    fn escape(&self) -> bool {
        {
            let mut state = self.0.state.borrow_mut();
            if state.go_to_line {
                state.go_to_line = false;
            } else if !state.span().is_empty() {
                state.anchor = state.caret;
            } else {
                return false;
            }
        }
        self.moved();
        true
    }

    fn node(&self, row: usize) -> Option<(u16, Option<bool>)> {
        let state = self.0.state.borrow();
        let rows = &state.shown.as_ref()?.content.rows;
        match (row < rows.len()).then(|| rows.row(row))? {
            Row::Node(node) => Some((node.depth, node.open)),
            _ => None,
        }
    }

    /// Folds an open node, else goes to the parent.
    fn tree_left(&self) {
        let row = self.selected_row();
        let Some((depth, open)) = self.node(row) else {
            return;
        };
        if open == Some(true) {
            return self.toggle(row);
        }
        let parent = (0..row)
            .rev()
            .find(|&r| self.node(r).is_some_and(|n| n.0 < depth));
        if let Some(parent) = parent {
            self.go(Motion::Lines(parent as isize - row as isize), false);
        }
    }

    /// Opens a folded node, else goes to the first child.
    fn tree_right(&self) {
        let row = self.selected_row();
        match self.node(row) {
            Some((_, Some(false))) => self.toggle(row),
            Some((_, Some(true))) => self.go(Motion::Lines(1), false),
            _ => {}
        }
    }

    /// Visual row, side and column under a point of the view.
    fn point(&self, x: f32, y: f32, side: Option<Side>) -> (usize, Side, f32) {
        let state = self.0.state.borrow();
        let frame = state.frame();
        let visual = ((y + state.scroll).max(0.0) / ROW_HEIGHT) as usize;
        let beside = state
            .shown
            .as_ref()
            .is_some_and(|s| s.content.rows.layout() == Layout::SideBySide);
        let side = match side {
            Some(side) => side,
            None if beside && x > frame.half => Side::Right,
            None => Side::Left,
        };
        let left = if side == Side::Right {
            frame.half + GUTTER
        } else {
            0.0
        };
        let column = ((x - left - frame.text_x) / state.cell).max(0.0);
        (visual, side, column)
    }

    pub(super) fn press(&self, x: f32, y: f32, shift: bool) {
        // shift extends on the side the selection is on
        let keep = shift.then(|| self.0.state.borrow().side);
        let (visual, side, column) = self.point(x, y, keep);
        let toggle = {
            let mut state = self.0.state.borrow_mut();
            let Some(shown) = &state.shown else { return };
            if visual >= shown.index.len() {
                return;
            }
            let (row, _) = shown.index.locate(visual);
            let logical = shown.content.rows.row(row);
            state.side = side;
            match logical {
                Row::Node(node) => {
                    state.put(Pos { row, byte: 0 }, false);
                    let chevron = 4.0 + 16.0 * f32::from(node.depth.min(30));
                    (node.open.is_some() && x >= chevron && x < chevron + 16.0).then_some(row)
                }
                Row::Gap { .. } => {
                    state.put(Pos { row, byte: 0 }, false);
                    Some(row)
                }
                Row::Text { .. } => {
                    if let Some((pos, upstream)) = state.at_visual(visual, column, true) {
                        state.put(pos, shift);
                        state.upstream = upstream;
                    }
                    None
                }
            }
        };
        match toggle {
            Some(row) => self.toggle(row),
            None => self.moved(),
        }
    }

    /// Extends the selection; past an edge the view follows, a row per move.
    pub(super) fn drag(&self, x: f32, y: f32) {
        {
            let mut state = self.0.state.borrow_mut();
            if y < 0.0 {
                let up = state.scroll - ROW_HEIGHT;
                state.scroll_to(up);
            } else if y > state.height {
                let down = state.scroll + ROW_HEIGHT;
                state.scroll_to(down);
            }
        }
        let side = self.0.state.borrow().side;
        let height = self.0.state.borrow().height;
        let (visual, _, column) = self.point(x, y.clamp(0.0, (height - 1.0).max(0.0)), Some(side));
        {
            let mut state = self.0.state.borrow_mut();
            let tree = state
                .shown
                .as_ref()
                .is_some_and(|s| s.content.rows.layout() == Layout::Tree);
            if tree {
                return;
            }
            if let Some((pos, upstream)) = state.at_visual(visual, column, true) {
                state.put(pos, true);
                state.upstream = upstream;
            }
        }
        self.moved();
    }

    pub(super) fn go_to(&self, text: &str) {
        let side = {
            let mut state = self.0.state.borrow_mut();
            state.go_to_line = false;
            state.side
        };
        match text.trim().parse::<u32>() {
            Ok(line) => self.reveal(side, line.saturating_sub(1), 0),
            Err(_) => self.publish(),
        }
    }
}
