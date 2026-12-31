//! Picking an area and changing it: pointer, arrow keys and window captures.

use tt_core::capture::geometry::{CORNERS_ONLY_BELOW, Handle};
use tt_core::capture::{Picture, Point, Rect};

use super::{
    Action, DRAG_THRESHOLD, Drag, Failure, Flow, HANDLE_REACH, Mode, Selection, Stage, Step,
    WindowError, WindowInfo,
};
use crate::output::Finish;

/// Smallest side of a selection resized by handle or keys.
const MIN_SIDE: u32 = 1;

impl Flow {
    pub(super) fn moved(&mut self, at: Point) -> Step {
        self.pointer = self.bounds.nearest(at);
        let threshold = self.scaled(DRAG_THRESHOLD, at);
        match &mut self.stage {
            Stage::Pick {
                press: Some(press),
                dragging,
                ..
            } => {
                let far = press.x.abs_diff(at.x).max(press.y.abs_diff(at.y)) >= threshold;
                // Window and Screen modes never drag a free area.
                *dragging = !matches!(self.mode, Mode::Window | Mode::Screen) && (*dragging || far);
            }
            Stage::Pick { press: None, .. } => {
                if self.mode == Mode::Screen {
                    self.screen_hover = None;
                    if let Some(idx) = self.screen_map.index_at(self.pointer) {
                        self.screen_focus = crate::pick::ScreenPick::Monitor(idx);
                    }
                } else if self.mode == Mode::Window {
                    self.window_hover = None;
                }
            }
            Stage::Selected { drag: Some(drag) } => {
                let drag = *drag;
                self.drag_selection(drag, self.pointer);
            }
            Stage::Selected { drag: None } => {}
            Stage::Annotate => {
                if let Some(editor) = &mut self.editor {
                    editor.moved(at);
                    self.follow_crop();
                }
            }
        }
        Step::Stay
    }

    pub(super) fn pressed(&mut self, at: Point, clicks: u8, control: bool) -> Step {
        if self.discard.is_some() {
            return Step::Stay;
        }
        if std::mem::take(&mut self.delay_menu) {
            return Step::Stay;
        }
        self.pointer = self.bounds.nearest(at);
        match self.stage {
            Stage::Pick { .. } => {
                self.stage = Stage::Pick {
                    press: Some(self.pointer),
                    press_control: control,
                    dragging: false,
                };
                Step::Stay
            }
            Stage::Selected { .. } => self.press_selected(at, clicks),
            Stage::Annotate => {
                if let Some(editor) = &mut self.editor {
                    editor.pressed(at);
                }
                Step::Stay
            }
        }
    }

    fn press_selected(&mut self, at: Point, clicks: u8) -> Step {
        let Some(rect) = self.selection.as_ref().map(|s| s.rect) else {
            return Step::Stay;
        };
        if !self.locked()
            && let Some(handle) = self.handle_under(at)
        {
            self.stage = Stage::Selected {
                drag: Some(Drag::Resize(handle)),
            };
            return Step::Stay;
        }
        if rect.contains(at) {
            if clicks >= 2 {
                if self.mode == Mode::Record {
                    return self.action(Action::RecordStart);
                }
                return Step::Finish(Finish::Copy);
            }
            if !self.locked() {
                self.stage = Stage::Selected {
                    drag: Some(Drag::Move {
                        from: at,
                        start: rect,
                    }),
                };
            }
        } else if !self.has_drawings() {
            self.unselect();
            self.stage = Stage::Pick {
                press: Some(self.pointer),
                press_control: false,
                dragging: false,
            };
        }
        Step::Stay
    }

    /// A window capture or masked multi-screen set with drawings keeps its size and place.
    pub(super) fn locked(&self) -> bool {
        self.has_drawings()
            && self
                .selection
                .as_ref()
                .is_some_and(|s| s.window.is_some() || s.screens.is_some())
    }

    pub(super) fn handle_under(&self, at: Point) -> Option<Handle> {
        let rect = self.selection.as_ref()?.rect;
        let small = self.scaled(CORNERS_ONLY_BELOW, at);
        rect.handle_at(at, self.scaled(HANDLE_REACH, at), small)
    }

    fn drag_selection(&mut self, drag: Drag, to: Point) {
        let bounds = self.bounds;
        let Some(rect) = self.selection.as_ref().map(|s| s.rect) else {
            return;
        };
        let new = match drag {
            Drag::Resize(handle) => rect.resized(handle, to, bounds, MIN_SIDE),
            Drag::Move { from, start } => start
                .translated(to.x - from.x, to.y - from.y)
                .clamped_into(bounds),
        };
        self.set_rect(new);
    }

    /// Moving or resizing a window capture or a masked screen set turns it into an ordinary
    /// area of the screen, visibly dropping the mask.
    fn set_rect(&mut self, rect: Rect) {
        if self.selection.as_ref().is_none_or(|s| s.rect == rect) {
            return;
        }
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.window.is_some() || s.screens.is_some())
        {
            self.drop_editor();
            self.restore_window();
        }
        if let Some(selection) = &mut self.selection {
            selection.screens = None;
            selection.rect = rect;
        }
    }

    pub(super) fn released(&mut self, at: Point, control: bool) -> Step {
        self.pointer = self.bounds.nearest(at);
        match &mut self.stage {
            Stage::Pick {
                press,
                press_control,
                dragging,
            } => {
                let dragged = *dragging;
                let ctrl = *press_control || control;
                let Some(start) = press.take() else {
                    return Step::Stay;
                };
                *press_control = false;
                *dragging = false;
                if dragged {
                    let rect = Rect::spanning(start, self.pointer);
                    self.select(rect, None, false);
                    self.picked()
                } else {
                    self.take_at(self.pointer, ctrl)
                }
            }
            Stage::Selected { drag } => {
                *drag = None;
                Step::Stay
            }
            Stage::Annotate => {
                if let Some(editor) = &mut self.editor {
                    editor.released(at);
                    self.follow_crop();
                }
                Step::Stay
            }
        }
    }

    pub(super) fn drag_lost(&mut self) -> Step {
        match &mut self.stage {
            Stage::Pick {
                press,
                press_control,
                dragging,
            } => {
                *press = None;
                *press_control = false;
                *dragging = false;
            }
            Stage::Selected { drag } => *drag = None,
            Stage::Annotate => {
                if let Some(editor) = &mut self.editor {
                    editor.cancel_drag();
                }
            }
        }
        Step::Stay
    }

    /// The window or screen at `at`, or the monitor when there is none.
    pub(super) fn take_at(&mut self, at: Point, control: bool) -> Step {
        if self.mode == Mode::Screen {
            let index = self.screen_map.index_at(at).or_else(|| {
                let bounds = self.monitor(at).bounds;
                self.screen_map
                    .tiles
                    .iter()
                    .position(|tile| tile.bounds() == bounds)
            });
            if let Some(index) = index {
                if control || !self.screen_ticked.is_empty() {
                    self.toggle_screen(index);
                } else {
                    let bounds = self.screen_map.tiles[index].bounds();
                    self.select(bounds, None, false);
                }
            }
            return Step::Stay;
        }
        match self.window_at(at) {
            Some(window) if self.mode == Mode::Window => self.take_window(&window),
            Some(window) => {
                if let Some(rect) = window.bounds.intersect(self.bounds) {
                    self.select(rect, None, window.blocked);
                }
                self.picked()
            }
            None => {
                if self.mode != Mode::Window {
                    let monitor = self.monitor(at).bounds;
                    self.select(monitor, None, false);
                }
                self.picked()
            }
        }
    }

    /// In scrolling mode a picked area goes straight to the capture; in record mode it must be
    /// one a recording can take.
    fn picked(&mut self) -> Step {
        match self.mode {
            Mode::Scrolling => self.scroll_selection(),
            Mode::Record => {
                self.check_record_area();
                Step::Stay
            }
            Mode::Region | Mode::Window | Mode::Screen => Step::Stay,
        }
    }

    /// The window's own pixels, or the frozen screen where they cannot be had.
    pub(super) fn take_window(&mut self, window: &WindowInfo) -> Step {
        match self.desk.window_picture(window.id) {
            Ok(picture) => {
                let rect = Rect {
                    origin: window.bounds.origin,
                    width: picture.width(),
                    height: picture.height(),
                };
                if let Err(failure) = self.show_window(rect, &picture) {
                    return Step::Fail(failure);
                }
                self.select(rect, Some(picture), window.blocked);
            }
            Err(WindowError::Closed) => {
                self.gone.push(window.id);
                self.message = Some("That window has closed.");
            }
            Err(WindowError::Unavailable) => {
                if let Some(rect) = window.bounds.intersect(self.bounds) {
                    self.select(rect, None, window.blocked);
                }
            }
        }
        Step::Stay
    }

    /// Lays the window's pixels over the frozen screen, where other windows may cover it.
    fn show_window(&mut self, rect: Rect, window: &Picture) -> Result<(), Failure> {
        let shown = self.over_frozen(rect.origin, window)?;
        self.patches.push((rect.origin, shown));
        Ok(())
    }

    /// `picture` as seen at `at`: its transparent pixels show the frozen screen.
    pub(super) fn over_frozen(&self, at: Point, picture: &Picture) -> Result<Picture, Failure> {
        let mut shown = self.desk.picture(Rect {
            origin: at,
            width: picture.width(),
            height: picture.height(),
        })?;
        for (under, over) in shown
            .bgra_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(picture.bgra().as_chunks::<4>().0)
        {
            let alpha = u32::from(over[3]);
            for i in 0..3 {
                let mixed = u32::from(over[i]) * alpha + u32::from(under[i]) * (255 - alpha);
                under[i] = ((mixed + 127) / 255) as u8;
            }
            under[3] = under[3].max(over[3]);
        }
        Ok(shown)
    }

    /// Puts the frozen pixels back where a window was laid over them.
    pub(super) fn restore_window(&mut self) {
        let Some(selection) = &mut self.selection else {
            return;
        };
        if selection.window.take().is_some()
            && let Ok(under) = self.desk.picture(selection.rect)
        {
            self.patches.push((selection.rect.origin, under));
        }
    }

    pub(super) fn select(&mut self, rect: Rect, window: Option<Picture>, blocked: bool) {
        self.select_with_screens(rect, window, None, blocked);
    }

    pub(super) fn select_with_screens(
        &mut self,
        rect: Rect,
        window: Option<Picture>,
        screens: Option<Vec<Rect>>,
        blocked: bool,
    ) {
        self.drop_editor();
        self.selection = Some(Selection {
            rect,
            window,
            screens,
            blocked,
        });
        self.stage = Stage::Selected { drag: None };
    }

    pub(super) fn toggle_screen(&mut self, index: usize) {
        if index >= self.screen_map.tiles.len() {
            return;
        }
        if let Some(pos) = self.screen_ticked.iter().position(|&i| i == index) {
            self.screen_ticked.remove(pos);
        } else {
            self.screen_ticked.push(index);
            self.screen_ticked.sort_unstable();
        }
        self.screen_focus = crate::pick::ScreenPick::Monitor(index);
    }

    pub(super) fn take_ticked_screens(&mut self) {
        if self.screen_ticked.is_empty() {
            return;
        }
        let Some(rect) = self.screen_map.bounds_of(&self.screen_ticked) else {
            return;
        };
        let all_ticked = self.screen_ticked.len() == self.screen_map.tiles.len();
        let one_ticked = self.screen_ticked.len() == 1;
        let allowed: Vec<Rect> = self
            .screen_ticked
            .iter()
            .filter_map(|&i| self.screen_map.tiles.get(i).map(|t| t.bounds()))
            .collect();
        self.screen_ticked.clear();
        self.unselect();
        if all_ticked || one_ticked {
            self.select(rect, None, false);
        } else {
            self.select_with_screens(rect, None, Some(allowed), false);
        }
    }

    pub(super) fn select_screen(&mut self) {
        self.unselect();
        let monitor = self.monitor(self.pointer).bounds;
        self.select(monitor, None, false);
    }

    pub(super) fn select_last_region(&mut self) {
        let Some(last) = self.last_region.clone() else {
            return;
        };
        if let Some(allowed) = last.screens {
            let present: Vec<Rect> = self
                .desk
                .monitors()
                .iter()
                .map(|m| m.bounds)
                .filter(|b| allowed.contains(b))
                .collect();
            let joined = present.iter().fold(Rect::default(), |all, &b| all.union(b));
            let Some(rect) = last.rect.intersect(joined) else {
                return;
            };
            self.unselect();
            let screens = (present.len() < self.desk.monitors().len()).then_some(present);
            self.select_with_screens(rect, None, screens, false);
            return;
        }
        let Some(rect) = last.rect.intersect(self.bounds) else {
            return;
        };
        self.unselect();
        self.select(rect, None, false);
    }

    pub(super) fn set_mode(&mut self, mode: Mode) -> Step {
        self.unselect();
        self.mode = mode;
        self.screen_hover = None;
        self.screen_ticked.clear();
        self.window_hover = None;
        if mode == Mode::Screen {
            if let Some(idx) = self.screen_map.index_at(self.pointer) {
                self.screen_focus = crate::pick::ScreenPick::Monitor(idx);
            }
            self.ensure_screen_thumbs();
        }
        Step::Stay
    }

    /// Prepares small frozen thumbnails for the Screen picker once per capture.
    fn ensure_screen_thumbs(&mut self) {
        if self.screen_thumbs.is_some() {
            return;
        }
        let per_monitor = self
            .screen_map
            .tiles
            .iter()
            .map(|tile| {
                let pic = self.desk.picture(tile.bounds()).ok()?;
                let tw = (tile.width * 2.0).round().clamp(32.0, 420.0) as u32;
                let th = (tile.height * 2.0).round().clamp(24.0, 240.0) as u32;
                crate::output::resample::thumbnail(&pic, tw, th)
            })
            .collect();
        let all = self
            .desk
            .picture(self.screen_map.desktop)
            .ok()
            .and_then(|pic| crate::output::resample::thumbnail(&pic, 280, 180));
        self.screen_thumbs = Some(std::sync::Arc::new(crate::toolbar::ScreenThumbs {
            per_monitor,
            all,
        }));
    }

    /// Arrow keys: the pointer (or Screen picker) while picking, the selection or a shape
    /// afterwards.
    pub(super) fn arrow(&mut self, dx: i32, dy: i32, control: bool) -> Step {
        match self.stage {
            Stage::Pick { .. } if self.mode == Mode::Screen => {
                self.screen_hover = None;
                self.screen_focus =
                    self.screen_map
                        .step(self.screen_focus, dx.signum(), dy.signum());
                Step::Stay
            }
            Stage::Pick { .. } => {
                let at = self.pointer;
                self.by_keys = true;
                self.moved(Point {
                    x: at.x.saturating_add(dx),
                    y: at.y.saturating_add(dy),
                })
            }
            Stage::Selected { .. } => {
                let Some(rect) = self.selection.as_ref().map(|s| s.rect) else {
                    return Step::Stay;
                };
                if self.locked() {
                    return Step::Stay;
                }
                let new = if control {
                    rect.grown(dx, dy, self.bounds, MIN_SIDE)
                } else {
                    rect.translated(dx, dy).clamped_into(self.bounds)
                };
                self.set_rect(new);
                Step::Stay
            }
            Stage::Annotate => {
                if let Some(editor) = &mut self.editor {
                    editor.nudge(dx, dy);
                }
                Step::Stay
            }
        }
    }

    /// Commands that only make sense while picking or with a selection.
    pub(super) fn pick_action(&mut self, action: Action) -> Step {
        match action {
            Action::Region => self.set_mode(Mode::Region),
            Action::Window => self.set_mode(Mode::Window),
            Action::Screen => {
                if self.desk.monitors().len() <= 1 {
                    self.select_screen();
                    Step::Stay
                } else {
                    self.set_mode(Mode::Screen)
                }
            }
            Action::PickScreen(index) => {
                if !self.screen_ticked.is_empty() {
                    self.toggle_screen(index);
                } else if let Some(tile) = self.screen_map.tiles.get(index) {
                    let bounds = tile.bounds();
                    self.unselect();
                    self.select(bounds, None, false);
                }
                Step::Stay
            }
            Action::ToggleScreen(index) => {
                self.toggle_screen(index);
                Step::Stay
            }
            Action::ToggleAllScreens => {
                if self.screen_ticked.len() == self.screen_map.tiles.len() {
                    self.screen_ticked.clear();
                } else {
                    self.screen_ticked = (0..self.screen_map.tiles.len()).collect();
                }
                Step::Stay
            }
            Action::TakeTickedScreens => {
                self.take_ticked_screens();
                Step::Stay
            }
            Action::PickAllScreens => {
                self.screen_ticked.clear();
                let all = self.bounds;
                self.unselect();
                self.select(all, None, false);
                Step::Stay
            }
            Action::HoverScreen(which) => {
                self.screen_hover = which;
                if let Some(pick) = which {
                    self.screen_focus = pick;
                }
                Step::Stay
            }
            Action::PickWindow(id) => {
                if let Some(window) = self.window_by_id(id) {
                    self.take_window(&window)
                } else {
                    Step::Stay
                }
            }
            Action::HoverWindow(id) => {
                self.window_hover = id;
                Step::Stay
            }
            Action::LastRegion => {
                self.select_last_region();
                Step::Stay
            }
            Action::DelayMenu => {
                self.delay_menu = !self.delay_menu;
                Step::Stay
            }
            Action::Delay(seconds) => Step::Delay(seconds),
            _ => Step::Stay,
        }
    }
}
