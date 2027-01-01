//! Keys, toolbar commands and the steps of `Esc`.

use super::{Action, Discard, Flow, Key, Mode, Stage, Step};
use crate::annotate::{Editor, Keyed, keyed};
use crate::output::Finish;
use crate::record::{Choices, text};
use tt_core::capture::record::plan::MIN_SIDE;

/// Arrow keys move this far with Shift.
const BIG_STEP: i32 = 10;

impl Flow {
    pub(super) fn key(&mut self, key: Key, shift: bool, control: bool) -> Step {
        // an open chooser takes the keys first
        if matches!(self.stage, Stage::Annotate)
            && self.discard.is_none()
            && self.editor.as_mut().is_some_and(|e| e.panel_key(key))
        {
            return Step::Stay;
        }
        if key == Key::Escape {
            return self.escape();
        }
        if self.discard.is_some() {
            // Enter keeps; `D` discards.
            return match key {
                Key::Enter => self.action(Action::Keep),
                Key::Char('D') => self.action(Action::Discard),
                _ => Step::Stay,
            };
        }
        if self.delay_menu {
            return match key {
                Key::Char('3') => Step::Delay(3),
                Key::Char('5') => Step::Delay(5),
                Key::Char('0') => Step::Delay(10),
                Key::Char('D') => self.action(Action::DelayMenu),
                Key::Tab => Step::FocusChrome,
                _ => Step::Stay,
            };
        }
        let step = if shift { BIG_STEP } else { 1 };
        match key {
            Key::Tab => Step::FocusChrome,
            Key::Left => self.arrow(-step, 0, control),
            Key::Right => self.arrow(step, 0, control),
            Key::Up => self.arrow(0, -step, control),
            Key::Down => self.arrow(0, step, control),
            _ => match self.stage {
                Stage::Pick { .. } => self.pick_key(key),
                Stage::Selected { .. } => self.selected_key(key, control),
                Stage::Annotate => self.annotate_key(key, control),
            },
        }
    }

    fn pick_key(&mut self, key: Key) -> Step {
        match key {
            Key::Space if self.mode == Mode::Screen => match self.screen_focus {
                crate::pick::ScreenPick::Monitor(i) => self.action(Action::ToggleScreen(i)),
                crate::pick::ScreenPick::All => self.action(Action::ToggleAllScreens),
            },
            Key::Enter if self.mode == Mode::Screen => {
                if !self.screen_ticked.is_empty() {
                    self.action(Action::TakeTickedScreens)
                } else {
                    match self.screen_hover.unwrap_or(self.screen_focus) {
                        crate::pick::ScreenPick::Monitor(i) => self.action(Action::PickScreen(i)),
                        crate::pick::ScreenPick::All => self.action(Action::PickAllScreens),
                    }
                }
            }
            Key::Enter if self.mode == Mode::Window => {
                if let Some(id) = self.window_hover {
                    self.action(Action::PickWindow(id))
                } else {
                    self.take_at(self.pointer, false)
                }
            }
            Key::Enter => self.take_at(self.pointer, false),
            Key::Char('A') if self.mode == Mode::Screen => self.action(Action::PickAllScreens),
            Key::Char('1') => self.action(Action::Region),
            Key::Char('2') => self.action(Action::Window),
            Key::Char('3') => self.action(Action::Screen),
            Key::Char('D') => self.action(Action::DelayMenu),
            Key::Char('S') if crate::SCROLLING_CAPTURE => self.action(Action::Scrolling),
            Key::Char('R') => self.action(Action::Record),
            Key::Char('L') => self.action(Action::LastRegion),
            Key::Char('G') => self.action(Action::Library),
            _ => Step::Stay,
        }
    }

    fn selected_key(&mut self, key: Key, control: bool) -> Step {
        if self.mode == Mode::Record {
            return self.setup_key(key);
        }
        match (key, control) {
            (Key::Char('R'), false) => self.action(Action::Record),
            (Key::Enter, _) => Step::Finish(Finish::Copy),
            (Key::Char('S'), true) => Step::Finish(Finish::Save),
            (Key::Char('S'), false) if crate::SCROLLING_CAPTURE => self.action(Action::Scrolling),
            (Key::Char('A'), false) => self.action(Action::Annotate),
            (Key::Char('E'), false) => Step::Finish(Finish::Preview),
            (Key::Char('P'), false) => self.action(Action::Pin),
            (Key::Char('T'), false) => self.action(Action::Read),
            (Key::Char('G'), false) => self.action(Action::Library),
            _ => Step::Stay,
        }
    }

    fn setup_key(&mut self, key: Key) -> Step {
        match key {
            Key::Enter => self.action(Action::RecordStart),
            Key::Char('F') => self.action(Action::OtherFormat),
            Key::Char('G') => self.action(Action::Library),
            Key::Char('S') => self.action(Action::SystemSound),
            Key::Char('M') => self.action(Action::Microphone),
            Key::Char('C') => self.action(Action::Clicks),
            Key::Char('D') => self.action(Action::Countdown),
            _ => Step::Stay,
        }
    }

    fn annotate_key(&mut self, key: Key, control: bool) -> Step {
        match keyed(key, control) {
            Some(Keyed::Do(action)) => return self.action(action),
            Some(Keyed::Delete) => {
                if let Some(editor) = &mut self.editor {
                    editor.delete();
                }
            }
            Some(Keyed::Size { up }) => {
                if let Some(editor) = &mut self.editor {
                    editor.step_size(up);
                }
            }
            None => {}
        }
        Step::Stay
    }

    pub(super) fn action(&mut self, action: Action) -> Step {
        if self.discard.is_some() && !matches!(action, Action::Keep | Action::Discard) {
            return Step::Stay;
        }
        // A command ends the text first; the text box's own end is that and nothing more.
        if let Some(editor) = &mut self.editor {
            editor.end_text();
        }
        if !matches!(action, Action::DelayMenu) {
            self.delay_menu = false;
        }
        match action {
            Action::OpenSettings => Step::OpenSettings,
            Action::Library => Step::OpenLibrary,
            Action::Close | Action::Cancel => self.ask_close(),
            Action::Copy => self.finish(Finish::Copy),
            Action::Save => self.finish(Finish::Save),
            Action::Edit => self.finish(Finish::Preview),
            Action::Pin => self.finish(Finish::Pin),
            Action::Read => self.finish(Finish::Read),
            Action::Annotate => self.annotate(),
            Action::Scrolling => self.scrolling(),
            Action::Record => self.record(),
            Action::RecordStart => self.record_selection(),
            Action::Format(format) => self.choose(|c| c.format = format),
            Action::OtherFormat => self.choose(|c| *c = c.other_format()),
            // a GIF has no sound: the choices stay as they are for the next MP4
            Action::SystemSound => self.choose(|c| c.system ^= !c.gif()),
            Action::Microphone => self.choose(|c| c.microphone ^= !c.gif()),
            Action::Clicks => self.choose(|c| c.clicks = !c.clicks),
            Action::Countdown => self.choose(|c| *c = c.next_countdown()),
            Action::Done => {
                self.leave_annotate();
                Step::Stay
            }
            Action::Keep => {
                self.discard = None;
                Step::Stay
            }
            Action::Discard => match self.discard.take() {
                Some(Discard::Back) => {
                    self.unselect();
                    Step::Stay
                }
                Some(Discard::Close) => Step::Close,
                Some(Discard::Scroll) => self.scroll_selection(),
                Some(Discard::Record) => self.enter_setup(),
                None => Step::Stay,
            },
            Action::TextDone => Step::Stay,
            Action::Tool(_)
            | Action::Colour(_)
            | Action::Pick(_)
            | Action::Width(_)
            | Action::Pixelate(_)
            | Action::Cell(_)
            | Action::Undo
            | Action::Redo => {
                if let Some(editor) = &mut self.editor {
                    editor.command(action);
                    self.follow_crop();
                }
                Step::Stay
            }
            _ => self.pick_action(action),
        }
    }

    fn finish(&self, finish: Finish) -> Step {
        match self.selection {
            Some(_) => Step::Finish(finish),
            None => Step::Stay,
        }
    }

    /// The strip's mode while nothing is selected, the toolbar's button afterwards.
    fn record(&mut self) -> Step {
        match self.stage {
            Stage::Pick { .. } => self.set_mode(Mode::Record),
            Stage::Selected { .. } if !self.hidden_monitors().is_empty() => {
                self.message = Some(text::ONE_SCREEN);
                Step::Stay
            }
            Stage::Selected { .. } if self.has_drawings() => {
                self.discard = Some(Discard::Record);
                Step::Stay
            }
            Stage::Selected { .. } => self.enter_setup(),
            Stage::Annotate => Step::Stay,
        }
    }

    /// The setup bar of a recording for the selection. A window's own pixels and drawings
    /// have no part in a recording.
    fn enter_setup(&mut self) -> Step {
        self.drop_editor();
        self.restore_window();
        self.mode = Mode::Record;
        self.check_record_area();
        Step::Stay
    }

    fn choose(&mut self, change: impl FnOnce(&mut Choices)) -> Step {
        if self.mode != Mode::Record || !matches!(self.stage, Stage::Selected { .. }) {
            return Step::Stay;
        }
        change(&mut self.choices);
        Step::Remember(self.choices)
    }

    /// A recording is of one monitor and at least 64 pixels a side; otherwise the selection
    /// goes and the reason is shown.
    pub(super) fn check_record_area(&mut self) -> bool {
        let Some(rect) = self.selection.as_ref().map(|s| s.rect) else {
            return false;
        };
        let one_screen = self
            .desk
            .monitors()
            .iter()
            .any(|m| m.bounds.intersect(rect) == Some(rect));
        let problem = if !one_screen {
            Some(text::ONE_SCREEN)
        } else if rect.width.min(rect.height) < MIN_SIDE {
            Some(text::TOO_SMALL)
        } else {
            None
        };
        if let Some(problem) = problem {
            self.unselect();
            self.message = Some(problem);
        }
        problem.is_none()
    }

    fn record_selection(&mut self) -> Step {
        // an MP4 needs Media Foundation; the hint says so
        let possible = self.video || self.choices.gif();
        if self.mode != Mode::Record || !possible || !self.check_record_area() {
            return Step::Stay;
        }
        match self.region() {
            Some(last) => Step::Record(last.rect, self.choices),
            None => Step::Stay,
        }
    }

    /// The strip's mode while nothing is selected, the toolbar's button afterwards.
    fn scrolling(&mut self) -> Step {
        if !crate::SCROLLING_CAPTURE {
            return Step::Stay;
        }
        match self.stage {
            Stage::Pick { .. } => self.set_mode(Mode::Scrolling),
            // Drawings cannot go on a picture that is not taken yet.
            Stage::Selected { .. } if self.has_drawings() => {
                self.discard = Some(Discard::Scroll);
                Step::Stay
            }
            Stage::Selected { .. } => self.scroll_selection(),
            Stage::Annotate => Step::Stay,
        }
    }

    /// The selection as the part that scrolls, when it is tall enough to be joined.
    pub(super) fn scroll_selection(&mut self) -> Step {
        if !crate::SCROLLING_CAPTURE {
            return Step::Stay;
        }
        match self.selection.as_ref().map(|s| s.rect) {
            Some(rect) if rect.height >= crate::scroll::MIN_HEIGHT => Step::Scroll(rect),
            Some(_) => {
                self.message = Some(crate::scroll::TOO_SHORT);
                if self.mode == Mode::Scrolling {
                    self.unselect();
                }
                Step::Stay
            }
            None => Step::Stay,
        }
    }

    fn ask_close(&mut self) -> Step {
        if self.has_drawings() {
            self.discard = Some(Discard::Close);
            Step::Stay
        } else {
            Step::Close
        }
    }

    /// One step back.
    fn escape(&mut self) -> Step {
        if self.discard.take().is_some() || std::mem::take(&mut self.delay_menu) {
            return Step::Stay;
        }
        let dragging = matches!(
            self.stage,
            Stage::Pick { press: Some(_), .. } | Stage::Selected { drag: Some(_) }
        ) || self.editor.as_ref().is_some_and(Editor::dragging);
        if dragging {
            return self.drag_lost();
        }
        match self.stage {
            Stage::Annotate => {
                if !self.editor.as_mut().is_some_and(Editor::back) {
                    self.leave_annotate();
                }
                Step::Stay
            }
            Stage::Selected { .. } => {
                if self.has_drawings() {
                    self.discard = Some(Discard::Back);
                } else {
                    self.unselect();
                }
                Step::Stay
            }
            Stage::Pick { .. } => {
                if self.mode == Mode::Screen && !self.screen_ticked.is_empty() {
                    self.screen_ticked.clear();
                    Step::Stay
                } else {
                    Step::Close
                }
            }
        }
    }

    fn annotate(&mut self) -> Step {
        let Some(selection) = &self.selection else {
            return Step::Stay;
        };
        let rect = selection.rect;
        if let Some(editor) = &mut self.editor {
            editor.set_crop(rect);
        } else {
            // A window or masked screen set is drawn on its own masked picture; a plain region
            // is drawn on the whole frozen desktop.
            let (base, origin) = match (&selection.window, &selection.screens) {
                (Some(window), _) => (window.clone(), rect.origin),
                (None, Some(allowed)) => match self.desk.picture_from(rect, allowed) {
                    Ok(masked) => (masked, rect.origin),
                    Err(failure) => return Step::Fail(failure),
                },
                (None, None) => match self.desk.picture(self.bounds) {
                    Ok(desktop) => (desktop, self.bounds.origin),
                    Err(failure) => return Step::Fail(failure),
                },
            };
            let percent = self.monitor(rect.origin).percent();
            self.editor = Editor::new(base, origin, rect, percent, self.desk.raster(), self.prefs);
        }
        if self.editor.is_some() {
            self.stage = Stage::Annotate;
        }
        Step::Stay
    }

    /// Back to the selection; drawings stay, an editor without any is let go.
    fn leave_annotate(&mut self) {
        if !matches!(self.stage, Stage::Annotate) {
            return;
        }
        if let Some(editor) = &mut self.editor {
            editor.leave();
        }
        self.redraw();
        self.follow_crop();
        if !self.has_drawings() {
            self.drop_editor();
        }
        self.stage = Stage::Selected { drag: None };
    }

    /// The crop tool and undo change what is selected.
    pub(super) fn follow_crop(&mut self) {
        if let (Some(editor), Some(selection)) = (&self.editor, &mut self.selection) {
            selection.rect = editor.crop();
        }
    }
}
