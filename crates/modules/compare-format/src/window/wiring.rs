//! Connects the callbacks of the window to the state behind it.

use std::rc::{Rc, Weak};

use slint::{CloseRequestResponse, ComponentHandle};

use super::pane::PaneId;
use super::{FormatTab, Inner};
use crate::ui::{Command, CompareData, FormatData};

/// Upgrades and guards a callback of the window.
#[derive(Clone)]
pub(super) struct Run(Weak<Inner>);

impl Run {
    pub(super) fn run<T: Default>(&self, work: impl FnOnce(&Inner) -> T) -> T {
        let Some(inner) = self.0.upgrade() else {
            return T::default();
        };
        if inner.closed.get() {
            return T::default();
        }
        let guard = inner.shell.services.context.clone();
        guard.guard(|| work(&inner)).unwrap_or_default()
    }

    fn format<T: Default>(&self, work: impl FnOnce(&FormatTab) -> T) -> T {
        self.run(|inner| work(&inner.format))
    }
}

/// A callback without arguments that goes to the Format tab.
macro_rules! on_format {
    ($data:expr, $run:expr, $on:ident, $work:expr) => {{
        let r = $run.clone();
        $data.$on(move || {
            r.format($work);
        });
    }};
}

impl Inner {
    pub(super) fn wire(self: &Rc<Self>) {
        let run = Run(Rc::downgrade(self));
        self.wire_window(&run);
        self.wire_format(&run);
        self.wire_compare(&run);
        let r = run.clone();
        self.ui
            .global::<FormatData<'_>>()
            .on_keyboard_lost(move || r.run(|w| w.enter_tab()));
        let r = run.clone();
        self.ui
            .global::<CompareData<'_>>()
            .on_keyboard_lost(move || r.run(|w| w.enter_tab()));
    }

    fn wire_window(&self, run: &Run) {
        let ui = &self.ui;
        let r = run.clone();
        ui.on_tab_requested(move |tab| r.run(|w| w.set_tab(tab)));
        let r = run.clone();
        ui.on_command(move |command: Command| r.run(|w| w.command(command)));
        let r = run.clone();
        ui.on_toast_expired(move || {
            r.run(|w| w.ui.set_toast("".into()));
        });
        let r = run.clone();
        ui.on_settings_requested(move || r.run(|w| w.shell.open_tool_settings()));
        let r = run.clone();
        ui.window().on_close_requested(move || {
            r.run(|w| w.close_later());
            // hidden when it is dropped, while it still has the keyboard to give back
            CloseRequestResponse::KeepWindowShown
        });
    }

    fn wire_format(&self, run: &Run) {
        let data = self.ui.global::<FormatData<'_>>();
        let r = run.clone();
        data.on_paste(move || r.run(|w| w.paste(PaneId::Input)));
        let r = run.clone();
        data.on_open(move || r.run(|w| w.open_file(PaneId::Input)));
        let r = run.clone();
        data.on_save_as(move || r.run(|w| w.save_as()));
        on_format!(data, run, on_edited, |f| f.typed());
        on_format!(data, run, on_clear, |f| f.clear());
        on_format!(data, run, on_copy_result, |f| {
            f.copy_result();
        });
        on_format!(data, run, on_expand_all, |f| f.expand_all());
        on_format!(data, run, on_collapse_all, |f| f.collapse_all());
        on_format!(data, run, on_copy_path, |f| {
            f.copy_path();
        });
        on_format!(data, run, on_copy_value, |f| {
            f.copy_value();
        });
        on_format!(data, run, on_go_to_error, |f| {
            f.go_to_error();
        });
        on_format!(data, run, on_toggle_duplicates, |f| f.toggle_duplicates());
        on_format!(data, run, on_cancel, |f| {
            f.cancel();
        });
        let r = run.clone();
        data.on_format_requested(move |i| r.format(|f| f.choose_format(i)));
        let r = run.clone();
        data.on_mode_requested(move |i| r.format(|f| f.choose_style(i)));
        let r = run.clone();
        data.on_indent_requested(move |i| r.format(|f| f.choose_indent(i)));
        let r = run.clone();
        data.on_view_requested(move |i| r.format(|f| f.choose_view(i)));
        let r = run.clone();
        data.on_search_edited(move |text| r.format(|f| f.search(&text)));
        let r = run.clone();
        data.on_search_step(move |by| r.format(|f| f.step_hit(by)));
        let r = run.clone();
        data.on_input_event(move |e| r.format(|f| f.input_event(e)));
        let r = run.clone();
        data.on_result_event(move |e| r.format(|f| f.result_event(e)));
        let r = run.clone();
        data.on_tree_event(move |e| r.format(|f| f.tree_event(e)));
    }
}
