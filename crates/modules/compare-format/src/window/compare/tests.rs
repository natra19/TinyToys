//! The Compare tab on the testing backend with the fake desktop. Nothing touches the machine's
//! clipboard, dialogs or focus.

mod look;
mod options;
mod results;
mod states;

use i_slint_backend_testing::{AccessibleRole, ElementQuery};
use slint::ComponentHandle;
use slint::platform::Key;

use crate::module::tests::Setup;
use crate::ui::{CompareData, ViewerEvent, ViewerEventKind};
use crate::window::Clip;

/// A window on the Compare tab.
fn opened() -> Setup {
    opened_with(|_| {})
}

fn opened_with(edit: impl FnOnce(&mut tt_core::Settings)) -> Setup {
    let setup = Setup::opened_with(edit);
    setup.ui().invoke_tab_requested(1);
    setup.settle();
    setup
}

fn data<T>(setup: &Setup, read: impl FnOnce(&CompareData<'_>) -> T) -> T {
    read(&setup.ui().global::<CompareData<'_>>())
}

fn act(setup: &Setup, work: impl FnOnce(&CompareData<'_>)) {
    data(setup, work);
    setup.settle();
}

fn status(setup: &Setup) -> String {
    data(setup, |d| d.get_status().to_string())
}

fn change(setup: &Setup) -> String {
    data(setup, |d| d.get_change().to_string())
}

fn stage(setup: &Setup) -> i32 {
    data(setup, |d| d.get_stage())
}

fn type_side(setup: &Setup, side: &str, text: &str) {
    setup.element(side).set_accessible_value(text);
    setup.settle();
}

/// Types both sides and presses Ctrl+Enter.
fn compared(left: &str, right: &str) -> Setup {
    let setup = opened();
    type_side(&setup, "cf-left", left);
    type_side(&setup, "cf-right", right);
    setup.key(&[Key::Control], Key::Return);
    setup
}

fn paste(setup: &Setup, id: &str, text: &str) {
    setup.click(id);
    setup.clipboard(Clip::Text(text.to_owned()));
}

/// The accessible names of the rows of the result that are in sight.
fn rows(setup: &Setup) -> Vec<String> {
    setup.settle();
    let mut all: Vec<String> = ElementQuery::from_root(&setup.ui())
        .match_descendants()
        .match_accessible_role(AccessibleRole::ListItem)
        .find_all()
        .iter()
        .filter_map(|e| e.accessible_label().map(|l| l.to_string()))
        .collect();
    // the query walks the tree more than once: keep the first round
    let round = all.iter().skip(1).position(|l| Some(l) == all.first());
    all.truncate(round.map_or(all.len(), |at| at + 1));
    all
}

fn viewer_key(setup: &Setup, key: impl Into<slint::SharedString>, shift: bool, ctrl: bool) {
    let event = ViewerEvent {
        kind: ViewerEventKind::Key,
        text: key.into(),
        shift,
        ctrl,
        ..Default::default()
    };
    act(setup, |d| {
        d.invoke_diff_event(event);
    });
}

/// What Ctrl+C in the result puts on the clipboard.
fn copied(setup: &Setup) -> String {
    viewer_key(setup, "c", false, true);
    setup
        .desktop
        .copies
        .borrow()
        .last()
        .cloned()
        .expect("a copy")
}

/// `count` numbered lines, with the given ones (0-based) replaced.
fn numbered(count: usize, replaced: &[(usize, &str)]) -> String {
    (0..count)
        .map(|i| {
            replaced
                .iter()
                .find(|r| r.0 == i)
                .map_or_else(|| format!("line {i}\n"), |r| format!("{}\n", r.1))
        })
        .collect()
}
