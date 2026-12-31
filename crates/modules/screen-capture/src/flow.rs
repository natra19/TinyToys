//! One capture from the frozen screen to a finished selection, as a state machine. It owns no
//! window and no thread: pointer and key input and toolbar commands go in, and what the overlay
//! and the chrome must show comes out ([`Flow::view`], [`Flow::chrome`], [`Flow::take_patches`]).
//!
//! `Esc` goes back one step: dialog or menu, a drag, text, tool, annotate, selection, overlay.

mod desk;
mod input;
mod keys;
mod output;
mod select;
mod steps;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;

use tt_core::capture::geometry::{Handle, monitor_at, scale_px};
use tt_core::capture::{Picture, Point, Rect};

pub(crate) use desk::{Desk, Failure, LastRegion, Monitor, WindowError, WindowInfo};
pub(crate) use input::{Action, Input, Mode, Step};
pub(crate) use keys::Key;

use crate::annotate::{Editor, Prefs};
use crate::pick::{ScreenMap, ScreenPick};
use crate::record::Choices;
use crate::toolbar::ScreenThumbs;

/// Shortest drag that is not a click, at 100 %.
const DRAG_THRESHOLD: u32 = 4;
/// How near a handle the pointer must be, at 100 %.
const HANDLE_REACH: u32 = 8;

/// The selected area.
struct Selection {
    rect: Rect,
    /// Set for a window captured by itself: its own pixels, placed at `rect`.
    window: Option<Picture>,
    /// Set for a ticked subset of monitors: only these monitor bounds are included; any
    /// unticked monitor intersecting `rect` stays transparent.
    screens: Option<Vec<Rect>>,
    blocked: bool,
}

#[derive(Clone, Copy)]
enum Drag {
    Resize(Handle),
    Move { from: Point, start: Rect },
}

enum Stage {
    /// Nothing selected; `press` is set while the left button is down.
    Pick {
        press: Option<Point>,
        press_control: bool,
        dragging: bool,
    },
    Selected {
        drag: Option<Drag>,
    },
    Annotate,
}

/// What the discard question leads to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Discard {
    Back,
    Close,
    /// On to a scrolling capture.
    Scroll,
    /// On to the recording of the selection.
    Record,
}

pub(crate) struct Flow {
    desk: Box<dyn Desk>,
    /// Around all monitors.
    bounds: Rect,
    stage: Stage,
    mode: Mode,
    /// Where the pointer is, moved by the mouse and by the arrow keys.
    pointer: Point,
    /// The arrow keys moved it last.
    by_keys: bool,
    selection: Option<Selection>,
    editor: Option<Editor>,
    prefs: Prefs,
    last_region: Option<LastRegion>,
    /// What the setup bar of a recording shows.
    choices: Choices,
    /// Windows can record an MP4.
    video: bool,
    delay_menu: bool,
    discard: Option<Discard>,
    /// A line for the user, such as a window that closed.
    message: Option<&'static str>,
    /// Windows that turned out to be gone.
    gone: Vec<isize>,
    patches: Vec<(Point, Picture)>,
    /// Monitors arranged in Windows' layout for the Screen picker.
    screen_map: ScreenMap,
    /// Focused choice in Screen mode.
    screen_focus: ScreenPick,
    /// Hovered entry in the Screen picker panel.
    screen_hover: Option<ScreenPick>,
    /// Sorted indices into `screen_map.tiles` ticked for multi-screen capture.
    screen_ticked: Vec<usize>,
    /// Thumbnails of each monitor and the joined desktop, prepared lazily on entering Screen mode.
    screen_thumbs: Option<Arc<ScreenThumbs>>,
    /// Highlighted window from the Window picker panel.
    window_hover: Option<isize>,
}

impl Flow {
    /// `None` when the desk has no monitor.
    pub(crate) fn new(
        desk: Box<dyn Desk>,
        pointer: Point,
        prefs: Prefs,
        last_region: Option<LastRegion>,
    ) -> Option<Self> {
        let bounds = desk
            .monitors()
            .iter()
            .fold(Rect::default(), |all, m| all.union(m.bounds));
        if bounds.is_empty() {
            return None;
        }
        let pointer = bounds.nearest(pointer);
        let screen_map = ScreenMap::layout(desk.monitors(), 420.0, 164.0);
        let initial_screen = screen_map
            .index_at(pointer)
            .map_or(ScreenPick::Monitor(0), ScreenPick::Monitor);
        Some(Self {
            desk,
            bounds,
            stage: Stage::Pick {
                press: None,
                press_control: false,
                dragging: false,
            },
            mode: Mode::Region,
            pointer,
            by_keys: false,
            selection: None,
            editor: None,
            prefs,
            last_region,
            choices: Choices::default(),
            video: true,
            delay_menu: false,
            discard: None,
            message: None,
            gone: Vec::new(),
            patches: Vec::new(),
            screen_map,
            screen_focus: initial_screen,
            screen_hover: None,
            screen_ticked: Vec::new(),
            screen_thumbs: None,
            window_hover: None,
        })
    }

    pub(crate) fn set_choices(&mut self, choices: Choices) {
        self.choices = choices;
    }

    pub(crate) fn set_video(&mut self, video: bool) {
        self.video = video;
    }

    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }

    /// The frozen pixels of `area`; `None` without memory.
    pub(crate) fn picture(&self, area: Rect) -> Option<Picture> {
        self.desk.picture(area).ok()
    }

    /// The setup bar over `region`, as before `Record`, with a line saying why it is back.
    pub(crate) fn show_setup_again(&mut self, region: Rect, message: &'static str) {
        self.select(region, None, false);
        self.mode = Mode::Record;
        self.message = Some(message);
    }

    pub(crate) fn handle(&mut self, input: Input) -> Step {
        if !matches!(input, Input::Moved { .. }) {
            self.message = None;
        }
        let step = match input {
            Input::Moved { at } => {
                self.by_keys = false;
                self.moved(at)
            }
            Input::Pressed {
                at,
                clicks,
                control,
            } => self.pressed(at, clicks, control),
            Input::Released { at, control } => self.released(at, control),
            Input::DragLost => self.drag_lost(),
            Input::Key {
                key,
                shift,
                control,
            } => self.key(key, shift, control),
            Input::Do(action) => self.action(action),
            Input::Text(text) => {
                if let Some(editor) = &mut self.editor {
                    editor.set_text(text);
                }
                Step::Stay
            }
        };
        self.redraw().unwrap_or(step)
    }

    /// Brings the drawings on the overlay up to date.
    fn redraw(&mut self) -> Option<Step> {
        let editor = self.editor.as_mut()?;
        let Ok(patches) = editor.patches() else {
            return Some(Step::Fail(Failure::Memory));
        };
        for (at, picture) in patches {
            if let Err(failure) = self.show(at, picture) {
                return Some(Step::Fail(failure));
            }
        }
        None
    }

    /// Queues a patch of the overlay.
    fn show(&mut self, at: Point, picture: Picture) -> Result<(), Failure> {
        let masked = self
            .selection
            .as_ref()
            .is_some_and(|s| s.window.is_some() || s.screens.is_some());
        let picture = if masked {
            self.over_frozen(at, &picture)?
        } else {
            picture
        };
        self.patches.push((at, picture));
        Ok(())
    }

    /// Unticked monitors that lie inside the current selection's bounding box.
    pub(super) fn hidden_monitors(&self) -> Vec<Rect> {
        let Some(selection) = &self.selection else {
            return Vec::new();
        };
        let Some(allowed) = &selection.screens else {
            return Vec::new();
        };
        self.screen_map.hidden_in(selection.rect, allowed)
    }

    pub(crate) fn take_patches(&mut self) -> Vec<(Point, Picture)> {
        std::mem::take(&mut self.patches)
    }

    /// The tool, colour, width and hide style, to keep for the next capture.
    pub(crate) fn prefs(&self) -> Prefs {
        self.editor.as_ref().map_or(self.prefs, Editor::prefs)
    }

    pub(crate) fn monitors(&self) -> Vec<Monitor> {
        self.desk.monitors().to_vec()
    }

    /// Whether a text is being typed.
    pub(crate) fn typing(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::typing)
    }

    fn monitor(&self, at: Point) -> Monitor {
        let all = self.desk.monitors();
        let bounds: Vec<Rect> = all.iter().map(|m| m.bounds).collect();
        all[monitor_at(at, &bounds).unwrap_or(0)]
    }

    fn scaled(&self, length: u32, at: Point) -> u32 {
        scale_px(length, self.monitor(at).percent())
    }

    fn has_drawings(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::has_drawings)
    }

    /// The frontmost visible (non-minimised) window holding `at`.
    fn window_at(&self, at: Point) -> Option<WindowInfo> {
        self.desk
            .windows()
            .iter()
            .find(|w| !w.minimized && !self.gone.contains(&w.id) && w.bounds.contains(at))
            .cloned()
    }

    /// A non-minimised capturable window by its handle.
    fn window_by_id(&self, id: isize) -> Option<WindowInfo> {
        self.desk
            .windows()
            .iter()
            .find(|w| w.id == id && !w.minimized && !self.gone.contains(&w.id))
            .cloned()
    }

    /// Stops showing drawings and forgets them.
    fn drop_editor(&mut self) {
        if let Some(mut editor) = self.editor.take() {
            self.prefs = editor.prefs();
            // Without memory the overlay keeps the drawing until it closes.
            if let Some((at, picture)) = editor.original() {
                let _ = self.show(at, picture);
            }
        }
    }

    /// Back to the frozen screen with nothing selected.
    fn unselect(&mut self) {
        self.drop_editor();
        self.restore_window();
        self.selection = None;
        self.stage = Stage::Pick {
            press: None,
            press_control: false,
            dragging: false,
        };
    }
}
