//! Connects the callbacks of the Compare tab to its state.

use slint::ComponentHandle;

use crate::ui::CompareData;
use crate::window::Inner;
use crate::window::pane::PaneId;
use crate::window::wiring::Run;

fn side(index: i32) -> PaneId {
    if index == 1 {
        PaneId::Right
    } else {
        PaneId::Left
    }
}

/// A callback that goes to the Compare tab.
macro_rules! on_compare {
    ($data:expr, $run:expr, $on:ident, |$tab:ident $(, $arg:ident)*| $work:expr) => {{
        let r = $run.clone();
        $data.$on(move |$($arg),*| {
            r.run(|w| {
                let $tab = &w.compare;
                $work;
            });
        });
    }};
}

impl Inner {
    pub(in crate::window) fn wire_compare(&self, run: &Run) {
        let data = self.ui.global::<CompareData<'_>>();
        let r = run.clone();
        data.on_paste(move |i| r.run(|w| w.paste(side(i))));
        let r = run.clone();
        data.on_open(move |i| r.run(|w| w.open_file(side(i))));
        let r = run.clone();
        data.on_input_event(move |i, e| {
            r.run(|w| w.compare.pane(side(i)).is_some_and(|p| p.event(e)))
        });
        let r = run.clone();
        data.on_diff_event(move |e| r.run(|w| w.compare.viewer.event(e)));
        on_compare!(data, run, on_edited, |c, i| c.typed(side(i)));
        on_compare!(data, run, on_clear, |c, i| c.clear(side(i)));
        on_compare!(data, run, on_focused, |c, i| c.note_focus(side(i)));
        on_compare!(data, run, on_stage_requested, |c, i| c.choose_stage(i));
        on_compare!(data, run, on_compare, |c| c.run(true));
        on_compare!(data, run, on_swap, |c| c.swap());
        on_compare!(data, run, on_as_json_requested, |c, on| c.set_as_json(on));
        on_compare!(data, run, on_view_requested, |c, i| c.choose_view(i));
        on_compare!(data, run, on_whitespace_requested, |c, i| c
            .choose_whitespace(i));
        on_compare!(data, run, on_ignore_case_requested, |c, on| c
            .set_ignore_case(on));
        on_compare!(data, run, on_ignore_eol_requested, |c, on| c
            .set_ignore_eol(on));
        on_compare!(data, run, on_collapse_requested, |c, on| c.set_collapse(on));
        on_compare!(data, run, on_step, |c, by| c.step(by));
        on_compare!(data, run, on_cancel, |c| c.cancel());
        on_compare!(data, run, on_go_to_error, |c| c.go_to_error());
        on_compare!(data, run, on_map_clicked, |c, at| c.go_to_map(at));
    }
}
