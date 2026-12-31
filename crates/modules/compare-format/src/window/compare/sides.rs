//! The `InputPane`s of Left and Right.

use slint::{ComponentHandle, SharedString};

use crate::ui::{CompareData, CompareWindow, PaneState, ViewerView};
use crate::window::pane::PaneUi;

pub(super) enum SideUi {
    Left(slint::Weak<CompareWindow>),
    Right(slint::Weak<CompareWindow>),
}

impl SideUi {
    fn data(&self, work: impl FnOnce(&CompareWindow, CompareData<'_>, bool)) {
        let (ui, left) = match self {
            Self::Left(ui) => (ui, true),
            Self::Right(ui) => (ui, false),
        };
        if let Some(ui) = ui.upgrade() {
            work(&ui, ui.global::<CompareData<'_>>(), left);
        }
    }
}

impl PaneUi for SideUi {
    fn state(&self) -> PaneState {
        let mut state = PaneState::default();
        self.data(|_, data, left| {
            state = if left {
                data.get_left()
            } else {
                data.get_right()
            };
        });
        state
    }

    fn set_state(&self, state: PaneState) {
        self.data(|_, data, left| {
            if left {
                data.set_left(state);
            } else {
                data.set_right(state);
            }
        });
    }

    fn text(&self) -> SharedString {
        let mut text = SharedString::new();
        self.data(|_, data, left| {
            text = if left {
                data.get_left_text()
            } else {
                data.get_right_text()
            };
        });
        text
    }

    fn set_text(&self, text: SharedString) {
        self.data(|_, data, left| {
            if left {
                data.set_left_text(text);
            } else {
                data.set_right_text(text);
            }
        });
    }

    fn selection(&self) -> (usize, usize) {
        let mut selection = (0, 0);
        self.data(|_, data, left| {
            let at = |int: i32| usize::try_from(int).unwrap_or(0);
            selection = if left {
                (at(data.get_left_anchor()), at(data.get_left_caret()))
            } else {
                (at(data.get_right_anchor()), at(data.get_right_caret()))
            };
        });
        selection
    }

    fn set_view(&self, view: ViewerView) {
        self.data(|_, data, left| {
            if left {
                data.set_left_view(view);
            } else {
                data.set_right_view(view);
            }
        });
    }

    fn hold_keyboard(&self) {
        self.data(|ui, _, _| ui.invoke_hold_keyboard());
    }
}
