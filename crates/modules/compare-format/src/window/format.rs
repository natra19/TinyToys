//! The Format tab: what was chosen, what came back, and when to run again. The result shown is
//! always of the input shown: anything older is dimmed, then replaced or removed.

mod actions;
mod render;

pub(crate) use actions::Saving;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::{ComponentHandle, SharedString};
use tt_core::settings::{self, CompareFormat, CompareTab, OutputView};

use super::TimerKind;
use super::compute::{self, Computed, Input, Output};
use super::pane::{Pane, PaneId, PaneUi};
use super::shell::Shell;
use super::tree::TreeView;
use crate::jobs::Slot;
use crate::ui::{CompareWindow, FormatData, PaneState, ViewerView};
use crate::viewer::Viewer;
use tt_format::tree::Tree;
use tt_format::{Error, Format, Indent, Style};

/// How long typing must pause before the input is validated.
pub(crate) const VALIDATE_AFTER: Duration = Duration::from_millis(300);
/// The choices of the dropdown after `Auto`.
const FORMATS: [Format; 6] = [
    Format::Json,
    Format::Jsonc,
    Format::Xml,
    Format::Yaml,
    Format::Toml,
    Format::Sql,
];
const RESULT_VIEWER: u8 = 10;

#[derive(Default)]
enum Outcome {
    /// No input.
    #[default]
    Empty,
    Unknown,
    Ready(Output),
    Failed(Error),
    Cancelled,
}

struct State {
    chosen: Option<Format>,
    /// What the last run took the input for.
    format: Option<Format>,
    style: Style,
    indent: Indent,
    view: OutputView,
    outcome: Outcome,
    /// The outcome is of older input.
    stale: bool,
    /// Why the tree of a valid input is missing.
    tree_error: Option<Error>,
    duplicates_open: bool,
}

pub(crate) struct FormatTab {
    me: Weak<FormatTab>,
    shell: Rc<Shell>,
    pub(crate) pane: Rc<Pane>,
    viewer: Viewer,
    tree: Rc<TreeView>,
    state: RefCell<State>,
    revision: Cell<u64>,
}

/// The `InputPane` of the Format tab.
struct InputUi(slint::Weak<CompareWindow>);

impl InputUi {
    fn data(&self, work: impl FnOnce(&CompareWindow, FormatData<'_>)) {
        if let Some(ui) = self.0.upgrade() {
            work(&ui, ui.global::<FormatData<'_>>());
        }
    }
}

impl PaneUi for InputUi {
    fn state(&self) -> PaneState {
        let mut state = PaneState::default();
        self.data(|_, data| state = data.get_input());
        state
    }

    fn set_state(&self, state: PaneState) {
        self.data(|_, data| data.set_input(state));
    }

    fn text(&self) -> SharedString {
        let mut text = SharedString::new();
        self.data(|_, data| text = data.get_input_text());
        text
    }

    fn set_text(&self, text: SharedString) {
        self.data(|_, data| data.set_input_text(text));
    }

    fn selection(&self) -> (usize, usize) {
        let mut selection = (0, 0);
        self.data(|_, data| {
            let at = |int: i32| usize::try_from(int).unwrap_or(0);
            selection = (at(data.get_input_anchor()), at(data.get_input_caret()));
        });
        selection
    }

    fn set_view(&self, view: ViewerView) {
        self.data(|_, data| data.set_input_view(view));
    }

    fn hold_keyboard(&self) {
        self.data(|ui, _| ui.invoke_hold_keyboard());
    }
}

pub(super) fn indent_of(stored: settings::Indent) -> Indent {
    match stored {
        settings::Indent::Two => Indent::Two,
        settings::Indent::Four => Indent::Four,
        settings::Indent::Tab => Indent::Tab,
    }
}

fn stored_indent(indent: Indent) -> settings::Indent {
    match indent {
        Indent::Two => settings::Indent::Two,
        Indent::Four => settings::Indent::Four,
        Indent::Tab => settings::Indent::Tab,
    }
}

impl FormatTab {
    pub(crate) fn new(shell: &Rc<Shell>, ui: &CompareWindow, stored: &CompareFormat) -> Rc<Self> {
        let pane = Pane::new(PaneId::Input, Box::new(InputUi(ui.as_weak())), shell);
        let tab = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            shell: shell.clone(),
            pane,
            viewer: Viewer::new("Result"),
            tree: TreeView::new(shell),
            state: RefCell::new(State {
                chosen: None,
                format: None,
                style: Style::Beautify,
                indent: indent_of(stored.indent),
                view: stored.output_view,
                outcome: Outcome::Empty,
                stale: false,
                tree_error: None,
                duplicates_open: false,
            }),
            revision: Cell::new(0),
        });
        let install = Rc::downgrade(&tab);
        shell.wire_viewer(
            &tab.viewer,
            RESULT_VIEWER,
            |ui, view| ui.global::<FormatData<'_>>().set_result_view(view),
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

    /// The input was typed in: what is shown is old until the pause is over.
    pub(crate) fn typed(&self) {
        self.pane.typed();
        self.outdate();
        let me = self.me.clone();
        let shell = self.shell.weak();
        self.shell.desktop().arm(
            TimerKind::Validate,
            VALIDATE_AFTER,
            Box::new(move || {
                Shell::guarded(&shell, |_| {
                    if let Some(tab) = me.upgrade() {
                        tab.run();
                    }
                });
            }),
        );
    }

    fn outdate(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
        self.shell.jobs.cancel(Slot::Format);
        self.shell.jobs.cancel(Slot::Tree);
        self.shell.jobs.cancel(Slot::CopyValue);
        self.tree.cancel();
        self.state.borrow_mut().stale = true;
        self.viewer.set_dimmed(true);
        self.tree.viewer.set_dimmed(true);
        self.shell.settle();
        self.render();
    }

    /// Validates and formats the input as it is now.
    pub(crate) fn run(&self) {
        self.shell.desktop().disarm(TimerKind::Validate);
        self.outdate();
        let text = self.pane.text();
        if text.trim().is_empty() {
            self.state.borrow_mut().format = None;
            self.set_outcome(Outcome::Empty);
            self.tree.set(None);
            return;
        }
        let input = {
            let state = self.state.borrow();
            Input {
                text,
                extension: self.pane.source().extension().map(str::to_owned),
                chosen: state.chosen,
                style: state.style,
                indent: state.indent,
                tree: state.view == OutputView::Tree,
            }
        };
        let me = self.me.clone();
        self.shell.submit(
            Slot::Format,
            move |cancel| compute::compute(&input, cancel),
            move |computed| {
                if let Some(tab) = me.upgrade() {
                    tab.apply(computed.ok());
                }
            },
        );
        self.render();
    }

    /// `None`: the job crashed.
    fn apply(&self, computed: Option<Computed>) {
        let Some(computed) = computed else {
            self.set_outcome(Outcome::Failed(Error::Crashed));
            self.tree.set(None);
            return;
        };
        self.state.borrow_mut().format = computed.format;
        let outcome = match computed.result {
            None => Outcome::Unknown,
            Some(Ok(output)) => Outcome::Ready(output),
            Some(Err(error)) => Outcome::Failed(error),
        };
        let (tree, tree_error) = match computed.tree {
            Some(Ok(tree)) => (Some(tree), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        self.state.borrow_mut().tree_error = tree_error;
        self.tree.set(tree);
        self.set_outcome(outcome);
        // Tree may have been chosen while the job ran
        self.build_tree();
    }

    /// Shows a new outcome and frees the old one on the worker.
    fn set_outcome(&self, outcome: Outcome) {
        let content = match &outcome {
            Outcome::Ready(output) => Some(output.content.clone()),
            _ => None,
        };
        // the viewer lets go of the old content first
        self.viewer.set_content(content);
        let old = {
            let mut state = self.state.borrow_mut();
            state.stale = false;
            if !matches!(outcome, Outcome::Ready(_)) {
                state.tree_error = None;
            }
            std::mem::replace(&mut state.outcome, outcome)
        };
        if let Outcome::Ready(output) = old {
            self.shell.jobs.discard((output.text, output.content));
        }
        self.tree.viewer.set_dimmed(false);
        self.render();
    }

    /// The tree view was asked for and there is a result but no tree yet.
    fn build_tree(&self) {
        let format = {
            let state = self.state.borrow();
            let wanted = state.view == OutputView::Tree
                && !state.stale
                && matches!(state.outcome, Outcome::Ready(_))
                && !self.tree.has_tree()
                && state.tree_error.is_none();
            wanted
                .then_some(state.format)
                .flatten()
                .filter(|&f| compute::has_tree(f))
        };
        let Some(format) = format else { return };
        let text = self.pane.text();
        let me = self.me.clone();
        self.shell.submit(
            Slot::Tree,
            move |cancel| Tree::build(format, &text, cancel),
            move |built| {
                let Some(tab) = me.upgrade() else { return };
                match built.unwrap_or(Err(Error::Crashed)) {
                    Ok(tree) => tab.tree.set(Some(tree)),
                    Err(error) => tab.state.borrow_mut().tree_error = Some(error),
                }
                tab.render();
            },
        );
    }

    /// Stops the work under way. What it would have replaced is old, so it goes.
    pub(crate) fn cancel(&self) -> bool {
        if !self.shell.working(CompareTab::Format) {
            return false;
        }
        let stale = self.state.borrow().stale;
        self.shell.desktop().disarm(TimerKind::Validate);
        // a tree that will not come: show what is chosen as what is there
        {
            let mut state = self.state.borrow_mut();
            if !stale && !self.tree.has_tree() && matches!(state.outcome, Outcome::Ready(_)) {
                state.view = OutputView::Text;
            }
        }
        self.shell.jobs.cancel_work(CompareTab::Format);
        self.shell.settle();
        if stale {
            self.tree.set(None);
            self.set_outcome(Outcome::Cancelled);
        } else {
            self.render();
        }
        true
    }

    pub(crate) fn settings_changed(&self, stored: &CompareFormat) {
        let indent = indent_of(stored.indent);
        let changed = std::mem::replace(&mut self.state.borrow_mut().indent, indent) != indent;
        if changed {
            self.run();
        }
    }

    /// Forgets everything and frees it on the worker.
    pub(crate) fn release(&self) {
        self.tree.set(None);
        self.set_outcome(Outcome::Empty);
        self.pane.release();
    }
}
