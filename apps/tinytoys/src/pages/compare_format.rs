//! Data and callbacks of the groups in `ui/pages/compare-format.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Settings;
use tt_core::settings::{CompareFormat, DiffView, Indent};

use crate::app::App;
use crate::ui::{CompareFormatState, MainWindow};

/// In the order of the lists.
const INDENTS: [Indent; 3] = [Indent::Two, Indent::Four, Indent::Tab];
const DIFF_VIEWS: [DiffView; 2] = [DiffView::SideBySide, DiffView::Unified];

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let shared = app.shared.compare_format.clone();
    window
        .global::<CompareFormatState>()
        .on_open(move || shared.open());
    let weak = Rc::downgrade(app);
    wire_choices(window, move |change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.compare_format));
            });
        }
    });
}

type Change = Box<dyn FnOnce(&mut CompareFormat)>;

/// A choice out of the list's range changes nothing.
fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<CompareFormatState>();
    let indent = save.clone();
    state.on_choose_indent(move |at| {
        if let Some(value) = chosen(&INDENTS, at) {
            indent(Box::new(move |settings| settings.indent = value));
        }
    });
    state.on_choose_diff_view(move |at| {
        if let Some(value) = chosen(&DIFF_VIEWS, at) {
            save(Box::new(move |settings| settings.diff_view = value));
        }
    });
}

fn chosen<T: Copy>(list: &[T], at: i32) -> Option<T> {
    list.get(usize::try_from(at).ok()?).copied()
}

fn position<T: PartialEq>(list: &[T], value: &T) -> i32 {
    let at = list.iter().position(|item| item == value);
    at.and_then(|at| i32::try_from(at).ok()).unwrap_or_default()
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<CompareFormatState>();
    let settings = &settings.compare_format;
    state.set_indent(position(&INDENTS, &settings.indent));
    state.set_diff_view(position(&DIFF_VIEWS, &settings.diff_view));
}

#[cfg(test)]
mod tests;
