//! What the user does: the window's keys, the toolbar, the list, the menu and the details.

use slint::{ComponentHandle, SharedString};
use tt_core::ModuleId;
use tt_core::settings::{PerformanceTab, UpdateSeconds};

use super::flow::{self, Overlay};
use super::{Inner, tab_index};
use crate::list::{Filter, Scope, SortKey};
use crate::ui::{Command, ConnData, OverlayData, PerfData, ProcData, RailKey};

const SORT_KEYS: [SortKey; 6] = [
    SortKey::Name,
    SortKey::Pid,
    SortKey::Cpu,
    SortKey::Memory,
    SortKey::Io,
    SortKey::Gpu,
];

impl Inner {
    /// Returns whether the key was used.
    pub(super) fn command(&self, command: Command) -> bool {
        let (covered, tab) = {
            let state = self.state.borrow();
            (state.flow.open(), state.view.tab)
        };
        if command == Command::Close {
            self.close_later();
            return true;
        }
        // the dialog or menu has its own keys
        if covered || self.history_confirming() {
            return false;
        }
        match command {
            Command::TabProcesses => self.set_tab(PerformanceTab::Processes),
            Command::TabPerformance => self.set_tab(PerformanceTab::Performance),
            Command::TabSystem => self.set_tab(PerformanceTab::System),
            Command::TabConnections => self.set_tab(PerformanceTab::Connections),
            Command::OtherTab => self.set_tab(match tab {
                PerformanceTab::Processes => PerformanceTab::Performance,
                PerformanceTab::Performance => PerformanceTab::System,
                PerformanceTab::System => PerformanceTab::Connections,
                PerformanceTab::Connections => PerformanceTab::Processes,
            }),
            Command::PreviousTab => self.set_tab(match tab {
                PerformanceTab::Processes => PerformanceTab::Connections,
                PerformanceTab::Performance => PerformanceTab::Processes,
                PerformanceTab::System => PerformanceTab::Performance,
                PerformanceTab::Connections => PerformanceTab::System,
            }),
            Command::FileUsers if tab == PerformanceTab::Processes => self.choose_file(),
            Command::FindWindow if tab == PerformanceTab::Processes => self.start_countdown(),
            Command::FileUsers | Command::FindWindow => return false,
            Command::Search if tab == PerformanceTab::Connections => {
                let data = self.ui.global::<ConnData<'_>>();
                data.set_search_serial(data.get_search_serial() + 1);
            }
            Command::Search if tab == PerformanceTab::Processes => {
                let data = self.ui.global::<ProcData<'_>>();
                data.set_search_serial(data.get_search_serial() + 1);
            }
            Command::Search => return false,
            Command::History => self.open_history(),
            // nothing on System info is sampled
            Command::Pause if tab == PerformanceTab::System => return false,
            // the strip has no Pause there
            Command::Pause if self.history_shown() => return false,
            Command::Pause => self.toggle_pause(),
            Command::SampleNow if tab == PerformanceTab::System => self.system_refresh(),
            Command::SampleNow => {
                if !self.state.borrow().view.paused {
                    self.services.engine.sample_now();
                }
            }
            Command::CopyAll => self.system_copy(true),
            Command::Escape => return self.escape(),
            Command::Close => {}
        }
        true
    }

    pub(super) fn close_later(&self) {
        let close = self.services.close.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || close());
    }

    /// The strip's Overlay toggle: the module owns the state and tells every window back,
    /// so no borrow of the window's state may live across this call.
    pub(super) fn overlay_clicked(&self) {
        (self.services.toggle_overlay)();
    }

    /// The strip's settings button: this tool's page, the window staying open.
    pub(super) fn settings_clicked(&self) {
        self.services.context.open_settings(ModuleId::Performance);
    }

    fn escape(&self) -> bool {
        if self.cancel_find() {
            return true;
        }
        let pending = {
            let mut state = self.state.borrow_mut();
            state.flow.drop_end()
        };
        if let Some(request) = pending {
            self.services.engine.cancel_end(request);
            return true;
        }
        if self.history_escape() {
            return true;
        }
        let tab = self.state.borrow().view.tab;
        if tab == PerformanceTab::Processes && self.state.borrow().files.is_some() {
            self.close_files();
            return true;
        }
        if tab == PerformanceTab::Connections {
            let filtered = !self.state.borrow().conns.filter().is_empty();
            if filtered {
                let data = self.ui.global::<ConnData<'_>>();
                data.set_filter(SharedString::new());
                self.conn_filter("");
            }
            return filtered;
        }
        if self.state.borrow().details_open {
            self.close_details();
            return true;
        }
        let filtered = !self.state.borrow().procs.chosen.filter().text.is_empty();
        if filtered {
            self.ui
                .global::<ProcData<'_>>()
                .set_filter(SharedString::new());
            self.filter_edited("");
        }
        filtered
    }

    pub(super) fn set_tab(&self, tab: PerformanceTab) {
        if self.state.borrow().view.tab == tab {
            return;
        }
        // arrows on the tab strip leave the keyboard there
        let on_strip = self.ui.get_tabs_focused();
        if !on_strip {
            self.ui.invoke_hold_keyboard();
        }
        self.abandon_overlay();
        self.cancel_find();
        let again = {
            let mut state = self.state.borrow_mut();
            state.view.tab = tab;
            state.wanted = None;
            state.conns.hold.pointer_over_list = false;
            // a list that goes away cannot say that the pointer left it
            state.procs.hold.pointer_over_list = false;
            let again = state.seen.contains(&tab);
            if !again {
                state.seen.push(tab);
            }
            again
        };
        if again {
            self.services.engine.retry_failed();
        }
        self.ui.global::<ProcData<'_>>().set_take_focus(!on_strip);
        self.ui.global::<PerfData<'_>>().set_take_focus(!on_strip);
        self.ui.global::<ConnData<'_>>().set_take_focus(!on_strip);
        self.ui.global::<ProcData<'_>>().set_reveal_wanted(false);
        self.ui
            .global::<crate::ui::SysData<'_>>()
            .set_take_focus(!on_strip);
        self.ui.set_tab(tab_index(tab));
        self.remember(move |s| s.last_tab = tab);
        self.apply_demand();
        self.history_sync();
        self.render();
        if tab == PerformanceTab::System {
            self.system_opened();
        }
    }

    /// Takes the dialog, the menu and an unanswered request away.
    pub(super) fn abandon_overlay(&self) {
        let request = {
            let mut state = self.state.borrow_mut();
            let request = state.flow.drop_end();
            state.flow.overlay = Overlay::None;
            request
        };
        if let Some(request) = request {
            self.services.engine.cancel_end(request);
        }
        flow::hide(&self.ui.global::<OverlayData<'_>>());
    }

    pub(super) fn toggle_pause(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.view.paused = !state.view.paused;
            if state.view.paused {
                // what is shown stays, whatever waited behind a held Ctrl
                state.freeze.discard();
            } else {
                state.perf.interrupt();
            }
        }
        self.show_settings();
        self.apply_demand();
        self.render();
    }

    pub(super) fn interval_chosen(&self, index: i32) {
        let seconds = match index {
            0 => UpdateSeconds::One,
            1 => UpdateSeconds::Two,
            _ => UpdateSeconds::Five,
        };
        {
            let mut state = self.state.borrow_mut();
            state.seconds = seconds;
            state.perf.set_interval(crate::demand::interval(seconds));
        }
        self.remember(move |s| s.update_seconds = seconds);
        self.show_settings();
        self.apply_demand();
        self.render();
    }

    pub(super) fn filter_edited(&self, text: &str) {
        {
            let mut state = self.state.borrow_mut();
            let scope = state.procs.chosen.filter().scope;
            state.procs.chosen.set_filter(Filter {
                text: text.to_owned(),
                scope,
            });
        }
        self.render();
    }

    pub(super) fn scope_chosen(&self, index: i32) {
        let scope = match index {
            1 => Scope::Apps,
            2 => Scope::Background,
            _ => Scope::All,
        };
        {
            let mut state = self.state.borrow_mut();
            let text = state.procs.chosen.filter().text.clone();
            state.procs.chosen.set_filter(Filter { text, scope });
        }
        self.render();
    }

    pub(super) fn group_toggled(&self, on: bool) {
        self.state.borrow_mut().procs.chosen.set_group_by_app(on);
        self.remember(move |s| s.group_by_app = on);
        self.show_settings();
        self.render();
    }

    pub(super) fn sort_chosen(&self, column: i32) {
        let Some(&key) = usize::try_from(column).ok().and_then(|c| SORT_KEYS.get(c)) else {
            return;
        };
        self.state.borrow_mut().procs.chosen.choose_sort(key);
        self.render();
    }

    pub(super) fn device_chosen(&self, index: i32) {
        let left = self.history_shown();
        self.close_history();
        if self.state.borrow_mut().perf.select(index) || left {
            self.device_moved();
        }
    }

    pub(super) fn rail_key(&self, key: RailKey) {
        if self.history_rail_key(key) {
            return;
        }
        if self.state.borrow_mut().perf.key(key) {
            self.device_moved();
        }
    }

    pub(super) fn device_moved(&self) {
        self.apply_demand();
        self.render();
    }

    pub(super) fn per_core_chosen(&self, on: bool) {
        self.state.borrow_mut().perf.per_core = on;
        self.render();
    }

    pub(super) fn graph_sized(&self, slot: i32, width: i32, height: i32) {
        if self.state.borrow_mut().perf.sized(slot, width, height) {
            self.render();
        }
    }

    pub(super) fn graph_hover(&self, slot: i32, fraction: f32) {
        self.state.borrow_mut().perf.hover(slot, fraction);
        self.render();
    }

    pub(super) fn graph_left(&self, slot: i32) {
        self.state.borrow_mut().perf.leave(slot);
        self.render();
    }

    pub(super) fn graph_step(&self, slot: i32, delta: i32) {
        self.state.borrow_mut().perf.step(slot, delta);
        self.render();
    }
}
