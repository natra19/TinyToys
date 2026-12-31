//! The Compare tab: the two sides, the options and when to compare again. The result shown is
//! always of the inputs and options shown: anything older is dimmed, then replaced or removed.
//!
//! The window calls [`Compare::shown`], [`Compare::hidden`], [`Compare::settings_changed`],
//! [`Compare::command`], [`Compare::changed`] (text arrived in a pane) and [`Compare::release`].

mod compute;
mod options;
mod render;
mod result;
mod sides;
mod source;
#[cfg(test)]
mod tests;
mod wiring;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use slint::ComponentHandle;
use tt_core::settings::{CompareFormat, CompareTab};

use self::compute::{Done, Input};
use self::options::Choices;
use self::sides::SideUi;
use super::pane::{Pane, PaneId};
use super::shell::Shell;
use crate::diff::DiffError;
use crate::jobs::Slot;
use crate::ui::{Command, CompareData, CompareWindow};
use crate::viewer::Viewer;

const DIFF_VIEWER: u8 = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Inputs,
    Result,
}

#[derive(Default)]
enum Outcome {
    /// Not compared, or an input or option changed since.
    #[default]
    None,
    Ready(Done),
    Failed(DiffError),
    Crashed,
    Cancelled,
}

/// A comparison under way.
#[derive(Clone, Copy)]
struct Pending {
    /// Asked for by the user: show the result and put the keyboard there.
    focus: bool,
}

struct State {
    choices: Choices,
    stage: Stage,
    outcome: Outcome,
    pending: Option<Pending>,
    /// The change the status names, from 0.
    change: usize,
    /// The side that had the keyboard last.
    focused: PaneId,
}

pub(crate) struct Compare {
    me: Weak<Compare>,
    shell: Rc<Shell>,
    left: Rc<Pane>,
    right: Rc<Pane>,
    pub(super) viewer: Viewer,
    state: RefCell<State>,
    diff_serial: Cell<i32>,
}

impl Compare {
    pub(crate) fn new(shell: &Rc<Shell>, ui: &CompareWindow, stored: &CompareFormat) -> Rc<Self> {
        let weak = ui.as_weak();
        let left = Pane::new(PaneId::Left, Box::new(SideUi::Left(weak.clone())), shell);
        let right = Pane::new(PaneId::Right, Box::new(SideUi::Right(weak)), shell);
        let tab = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            shell: shell.clone(),
            left,
            right,
            viewer: Viewer::new("Differences"),
            state: RefCell::new(State {
                choices: Choices::of(stored),
                stage: Stage::Inputs,
                outcome: Outcome::None,
                pending: None,
                change: 0,
                focused: PaneId::Left,
            }),
            diff_serial: Cell::new(0),
        });
        let install = Rc::downgrade(&tab);
        shell.wire_viewer(
            &tab.viewer,
            DIFF_VIEWER,
            |ui, view| ui.global::<CompareData<'_>>().set_diff_view(view),
            move |indexed| {
                if let Some(tab) = install.upgrade() {
                    tab.viewer.install(indexed);
                }
            },
        );
        let told = tab.me.clone();
        shell.on_working(move |_| {
            if let Some(tab) = told.upgrade() {
                tab.render();
            }
        });
        tab.render();
        tab
    }

    pub(crate) fn shown(&self) {
        let stage = self.state.borrow().stage;
        match stage {
            Stage::Inputs => self.focus_side(),
            Stage::Result => self.focus_diff(),
        }
    }

    pub(crate) fn hidden(&self) {
        // the user went elsewhere: a late result must not take the keyboard
        if let Some(pending) = &mut self.state.borrow_mut().pending {
            pending.focus = false;
        }
    }

    pub(crate) fn command(&self, command: Command) -> bool {
        let in_result = self.state.borrow().stage == Stage::Result;
        match command {
            Command::Compare => {
                self.run(true);
                true
            }
            Command::NextChange => self.step(1),
            Command::PreviousChange => self.step(-1),
            Command::Cancel => self.cancel(),
            Command::Escape if in_result => {
                self.show_inputs();
                true
            }
            Command::Escape => self.side(self.focused_pane()).drop_selection(),
            Command::GoToError => self.go_to_error(),
            _ => false,
        }
    }

    pub(crate) fn pane(&self, id: PaneId) -> Option<Rc<Pane>> {
        (id != PaneId::Input).then(|| self.side(id).clone())
    }

    /// Where a key that names no side goes: the focused one, else Left.
    pub(crate) fn focused_pane(&self) -> PaneId {
        self.state.borrow().focused
    }

    fn side(&self, id: PaneId) -> &Rc<Pane> {
        match id {
            PaneId::Right => &self.right,
            PaneId::Left | PaneId::Input => &self.left,
        }
    }

    fn note_focus(&self, id: PaneId) {
        self.state.borrow_mut().focused = id;
    }

    /// Text arrived in one of its panes.
    pub(crate) fn changed(&self, _id: PaneId) {
        self.outdated();
    }

    fn typed(&self, id: PaneId) {
        self.side(id).typed();
        self.invalidate();
    }

    fn clear(&self, id: PaneId) {
        self.side(id).clear();
        self.outdated();
    }

    /// An input or an option changed: compare again if a result is shown or awaited,
    /// otherwise drop it.
    fn outdated(&self) {
        let (shown, pending) = {
            let state = self.state.borrow();
            (state.stage == Stage::Result, state.pending)
        };
        if shown || pending.is_some() {
            self.run(pending.is_some_and(|p| p.focus));
        } else {
            self.invalidate();
        }
    }

    fn invalidate(&self) {
        self.shell.jobs.cancel(Slot::Compare);
        self.state.borrow_mut().pending = None;
        self.shell.settle();
        self.set_outcome(Outcome::None);
    }

    fn run(&self, focus: bool) {
        if self.left.len() == 0 && self.right.len() == 0 {
            self.invalidate();
            if self.state.borrow().stage == Stage::Result {
                self.show_inputs();
            }
            return;
        }
        let input = Input {
            texts: [self.left.text(), self.right.text()],
            extensions: [&self.left, &self.right]
                .map(|pane| pane.source().extension().map(str::to_owned)),
            options: self.state.borrow().choices.options(),
        };
        self.state.borrow_mut().pending = Some(Pending { focus });
        // what is shown is old until the answer arrives
        self.viewer.set_dimmed(true);
        let me = self.me.clone();
        self.shell.submit(
            Slot::Compare,
            move |cancel| compute::compute(&input, cancel),
            move |done| {
                if let Some(tab) = me.upgrade() {
                    tab.apply(done.ok());
                }
            },
        );
        self.render();
    }

    /// Stops the work under way. What it would have replaced is old, so it goes.
    fn cancel(&self) -> bool {
        if !self.shell.working(CompareTab::Compare) {
            return false;
        }
        let pending = self.state.borrow().pending.is_some();
        for slot in [Slot::Compare, Slot::Left, Slot::Right] {
            self.shell.jobs.cancel(slot);
        }
        if pending {
            self.stopped();
        }
        self.shell.settle();
        true
    }

    fn stopped(&self) {
        self.state.borrow_mut().pending = None;
        self.set_outcome(Outcome::Cancelled);
        if self.state.borrow().stage == Stage::Result {
            self.show_inputs();
        }
    }

    /// Forgets everything and frees it on the worker.
    pub(crate) fn release(&self) {
        self.state.borrow_mut().pending = None;
        self.set_outcome(Outcome::None);
        self.left.release();
        self.right.release();
    }

    fn swap(&self) {
        let (text, source) = (self.left.text(), self.left.source());
        let (other, other_source) = (self.right.text(), self.right.source());
        self.left.load(other.to_string(), other_source);
        self.right.load(text.to_string(), source);
        self.outdated();
    }

    fn choose_stage(&self, index: i32) {
        if index == 0 {
            if let Some(pending) = &mut self.state.borrow_mut().pending {
                pending.focus = false;
            }
            self.show_inputs();
        } else if matches!(self.state.borrow().outcome, Outcome::Ready(_)) {
            self.show_result(true);
            self.render();
        } else {
            self.run(true);
        }
    }

    /// The keyboard is on the Inputs and Result strip, which stays when the stage changes, or
    /// in the Options menu, which stays over it: a new stage must not take it from there.
    fn keyboard_stays(&self) -> bool {
        self.shell.ui.upgrade().is_some_and(|ui| {
            let data = ui.global::<CompareData<'_>>();
            data.get_stage_tabs_focused() || data.get_menu_open()
        })
    }

    /// Switches to the result; `focus` puts the keyboard there.
    fn show_result(&self, focus: bool) {
        let focus = focus && !self.keyboard_stays();
        // the text box with the keyboard is about to go
        if focus
            && self.state.borrow().stage == Stage::Inputs
            && let Some(ui) = self.shell.ui.upgrade()
        {
            ui.invoke_hold_keyboard();
        }
        self.state.borrow_mut().stage = Stage::Result;
        if focus {
            self.focus_diff();
        }
    }

    pub(crate) fn in_result(&self) -> bool {
        self.state.borrow().stage == Stage::Result
    }

    /// Back to the inputs, with the keyboard in the side that had it.
    fn show_inputs(&self) {
        // on the other tab, or on the stage strip, the keyboard stays where it is
        let ui = self
            .shell
            .ui
            .upgrade()
            .filter(|ui| ui.get_tab() == 1 && !self.keyboard_stays());
        if let Some(ui) = &ui {
            ui.invoke_hold_keyboard();
        }
        self.state.borrow_mut().stage = Stage::Inputs;
        self.render();
        if ui.is_some() {
            self.focus_side();
        }
    }

    fn focus_side(&self) {
        self.side(self.focused_pane()).focus();
    }

    fn focus_diff(&self) {
        self.diff_serial.set(self.diff_serial.get().wrapping_add(1));
        if let Some(ui) = self.shell.ui.upgrade() {
            ui.global::<CompareData<'_>>()
                .set_diff_focus_serial(self.diff_serial.get());
        }
    }
}
