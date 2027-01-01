//! Connects the window's callbacks to the handlers, each under the module's guard.

use std::rc::Rc;

use slint::ComponentHandle;

use super::native::Signal;
use super::{Inner, native};
use crate::ui::{ConnData, DetailsData, FileData, OverlayData, PerfData, ProcData};

impl Inner {
    /// Runs `work` under the module's guard, if the window is still there.
    pub(super) fn guarded(me: &std::rc::Weak<Self>, work: impl FnOnce(&Rc<Self>)) {
        if let Some(inner) = me.upgrade() {
            let context = inner.services.context.clone();
            context.guard(|| work(&inner));
        }
    }

    pub(super) fn wire(&self) {
        self.wire_window();
        self.wire_processes();
        self.wire_details();
        self.wire_overlay();
        self.wire_performance();
        self.wire_system();
        self.wire_connections();
        self.wire_files();
        self.wire_history();
    }

    fn wire_window(&self) {
        let me = self.me.clone();
        self.ui.on_command(move |command| {
            me.upgrade()
                .and_then(|i| i.services.context.clone().guard(|| i.command(command)))
                .unwrap_or(false)
        });
        let me = self.me.clone();
        self.ui.on_tab_requested(move |tab| {
            Self::guarded(&me, |i| {
                use tt_core::settings::PerformanceTab;
                i.set_tab(match tab {
                    1 => PerformanceTab::Performance,
                    2 => PerformanceTab::System,
                    3 => PerformanceTab::Connections,
                    _ => PerformanceTab::Processes,
                });
            });
        });
        let me = self.me.clone();
        self.ui.window().on_close_requested(move || {
            Self::guarded(&me, |i| i.close_later());
            slint::CloseRequestResponse::KeepWindowShown
        });
        let me = self.me.clone();
        self.ui.on_overlay_clicked(move || {
            Self::guarded(&me, |i| i.overlay_clicked());
        });
        let me = self.me.clone();
        self.ui.on_settings_clicked(move || {
            Self::guarded(&me, |i| i.settings_clicked());
        });
        let me = self.me.clone();
        native::watch(self.ui.window(), move |signal| {
            Self::guarded(&me, |i| i.signal(signal));
        });
    }

    fn signal(&self, signal: Signal) {
        match signal {
            Signal::Minimized(minimized) => self.minimized(minimized),
            Signal::Modifiers { control, alt } => {
                self.change_freeze(|f| f.modifiers(control, alt));
            }
            Signal::Focused(focused) => {
                if !focused {
                    self.drag_lost();
                }
                self.change_freeze(|f| f.focused(focused));
            }
            Signal::Dropped(path) => self.file_dropped(path),
        }
    }

    fn wire_connections(&self) {
        let data = self.ui.global::<ConnData<'_>>();
        let me = self.me.clone();
        data.on_filter_edited(move |text| Self::guarded(&me, |i| i.conn_filter(&text)));
        let me = self.me.clone();
        data.on_listening_chosen(move |on| Self::guarded(&me, |i| i.conn_listening(on)));
        let me = self.me.clone();
        data.on_sort_chosen(move |column| Self::guarded(&me, |i| i.conn_sort(column)));
        let me = self.me.clone();
        data.on_row_clicked(move |row| Self::guarded(&me, |i| i.conn_select(row)));
        let me = self.me.clone();
        data.on_row_double_clicked(move |row| {
            Self::guarded(&me, |i| {
                i.conn_select(row);
                i.conn_show();
            });
        });
        let me = self.me.clone();
        data.on_key(move |key| Self::guarded(&me, |i| i.conn_key(key)));
        let me = self.me.clone();
        data.on_pointer_over(move |over| Self::guarded(&me, |i| i.conn_pointer(over)));
        let me = self.me.clone();
        data.on_retry(move || Self::guarded(&me, |i| i.conn_retry()));
    }

    fn wire_files(&self) {
        let data = self.ui.global::<FileData<'_>>();
        let me = self.me.clone();
        data.on_close_clicked(move || Self::guarded(&me, |i| i.close_files()));
        let me = self.me.clone();
        data.on_again_clicked(move || Self::guarded(&me, |i| i.check_again()));
        let me = self.me.clone();
        data.on_choose_clicked(move || Self::guarded(&me, |i| i.choose_file()));
        let me = self.me.clone();
        data.on_show_clicked(move |row| Self::guarded(&me, |i| i.show_holder(row)));
        let me = self.me.clone();
        data.on_end_clicked(move |row| Self::guarded(&me, |i| i.end_holder(row)));
    }

    fn wire_processes(&self) {
        let data = self.ui.global::<ProcData<'_>>();
        let me = self.me.clone();
        data.on_filter_edited(move |text| Self::guarded(&me, |i| i.filter_edited(&text)));
        let me = self.me.clone();
        data.on_scope_chosen(move |scope| Self::guarded(&me, |i| i.scope_chosen(scope)));
        let me = self.me.clone();
        data.on_group_toggled(move |on| Self::guarded(&me, |i| i.group_toggled(on)));
        let me = self.me.clone();
        data.on_sort_chosen(move |column| Self::guarded(&me, |i| i.sort_chosen(column)));
        let me = self.me.clone();
        data.on_row_clicked(move |row| Self::guarded(&me, |i| i.select_row(row)));
        let me = self.me.clone();
        data.on_row_double_clicked(move |row| Self::guarded(&me, |i| i.double_clicked(row)));
        let me = self.me.clone();
        data.on_row_toggled(move |row| Self::guarded(&me, |i| i.toggle_row(row)));
        let me = self.me.clone();
        data.on_row_menu(move |row, x, y| Self::guarded(&me, |i| i.open_menu(row, x, y)));
        let me = self.me.clone();
        data.on_key(move |key| Self::guarded(&me, |i| i.list_key(key)));
        let me = self.me.clone();
        data.on_pointer_over(move |over| Self::guarded(&me, |i| i.pointer_over(over)));
        let me = self.me.clone();
        data.on_end_clicked(move || Self::guarded(&me, |i| i.end_requested(false)));
        let me = self.me.clone();
        data.on_details_clicked(move || Self::guarded(&me, |i| i.details_button()));
        let me = self.me.clone();
        data.on_file_users_clicked(move || Self::guarded(&me, |i| i.choose_file()));
        let me = self.me.clone();
        data.on_find_pressed(move || Self::guarded(&me, |i| i.find_pressed()));
        let me = self.me.clone();
        data.on_find_released(move || Self::guarded(&me, |i| i.find_released()));
        let me = self.me.clone();
        data.on_find_cancelled(move || Self::guarded(&me, |i| i.drag_lost()));
        let me = self.me.clone();
        data.on_find_countdown(move || Self::guarded(&me, |i| i.start_countdown()));
    }

    fn wire_details(&self) {
        let data = self.ui.global::<DetailsData<'_>>();
        let me = self.me.clone();
        data.on_close_clicked(move || Self::guarded(&me, |i| i.close_details()));
        let me = self.me.clone();
        data.on_end_clicked(move || Self::guarded(&me, |i| i.end_requested(false)));
        let me = self.me.clone();
        data.on_tree_clicked(move || Self::guarded(&me, |i| i.end_requested(true)));
        let me = self.me.clone();
        data.on_open_clicked(move || {
            Self::guarded(&me, |i| {
                if let Some(row) = i.selected_id() {
                    i.open_location(&row);
                }
            });
        });
        let me = self.me.clone();
        data.on_copy_clicked(move |id| Self::guarded(&me, |i| i.details_copy(&id)));
        let me = self.me.clone();
        data.on_more_clicked(move |x, y| Self::guarded(&me, |i| i.details_more(x, y)));
    }

    fn wire_overlay(&self) {
        let data = self.ui.global::<OverlayData<'_>>();
        let me = self.me.clone();
        data.on_menu_picked(move |id| Self::guarded(&me, |i| i.menu_picked(&id)));
        let me = self.me.clone();
        data.on_menu_closed(move || Self::guarded(&me, |i| i.menu_closed()));
        let me = self.me.clone();
        data.on_confirmed(move || Self::guarded(&me, |i| i.confirmed()));
        let me = self.me.clone();
        data.on_primary(move || Self::guarded(&me, |i| i.open_task_manager()));
        let me = self.me.clone();
        data.on_cancelled(move || Self::guarded(&me, |i| i.cancelled()));
    }

    fn wire_performance(&self) {
        let data = self.ui.global::<PerfData<'_>>();
        let me = self.me.clone();
        data.on_interval_chosen(move |index| Self::guarded(&me, |i| i.interval_chosen(index)));
        let me = self.me.clone();
        data.on_pause_clicked(move || Self::guarded(&me, |i| i.toggle_pause()));
        let me = self.me.clone();
        data.on_device_chosen(move |index| Self::guarded(&me, |i| i.device_chosen(index)));
        let me = self.me.clone();
        data.on_rail_key(move |key| Self::guarded(&me, |i| i.rail_key(key)));
        let me = self.me.clone();
        data.on_per_core_chosen(move |on| Self::guarded(&me, |i| i.per_core_chosen(on)));
        let me = self.me.clone();
        data.on_graph_sized(move |slot, w, h| Self::guarded(&me, |i| i.graph_sized(slot, w, h)));
        let me = self.me.clone();
        data.on_graph_hover(move |slot, at| Self::guarded(&me, |i| i.graph_hover(slot, at)));
        let me = self.me.clone();
        data.on_graph_left(move |slot| Self::guarded(&me, |i| i.graph_left(slot)));
        let me = self.me.clone();
        data.on_graph_step(move |slot, delta| Self::guarded(&me, |i| i.graph_step(slot, delta)));
    }
}
