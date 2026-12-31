//! Connects the view's callbacks to the handlers.

use slint::ComponentHandle;

use super::super::Inner;
use super::state::State;
use super::text;
use crate::ui::HistData;

impl Inner {
    pub(in crate::window) fn wire_history(&self) {
        let data = self.ui.global::<HistData<'_>>();
        data.set_cost(text::COST.into());
        data.set_preset(0);
        self.state.borrow().history.drawn.connect(&data);
        let me = self.me.clone();
        data.on_entry_clicked(move || Self::guarded(&me, |i| i.open_history()));
        let me = self.me.clone();
        data.on_preset_chosen(move |index| {
            Self::guarded(&me, |i| {
                i.history_act(|state, now| {
                    state.choose_preset(usize::try_from(index).unwrap_or(0), now);
                });
            });
        });
        let me = self.me.clone();
        data.on_now_clicked(move || Self::guarded(&me, |i| i.history_act(State::latest)));
        let me = self.me.clone();
        data.on_previous_clicked(move || Self::guarded(&me, |i| i.history_jump(-1)));
        let me = self.me.clone();
        data.on_next_clicked(move || Self::guarded(&me, |i| i.history_jump(1)));
        let me = self.me.clone();
        data.on_turn_on_clicked(move || {
            Self::guarded(&me, |i| i.remember(|s| s.record_history = true));
        });
        self.wire_history_clear(&data);
        self.wire_history_charts(&data);
    }

    fn wire_history_clear(&self, data: &HistData<'_>) {
        let me = self.me.clone();
        data.on_clear_clicked(move || Self::guarded(&me, |i| i.history_confirm(true)));
        let me = self.me.clone();
        data.on_clear_cancelled(move || Self::guarded(&me, |i| i.history_confirm(false)));
        let me = self.me.clone();
        data.on_clear_confirmed(move || {
            Self::guarded(&me, |i| {
                i.history_confirm(false);
                let archive = i.state.borrow().history.archive.clone();
                if let Some(archive) = archive {
                    archive.clear();
                }
            });
        });
    }

    fn wire_history_charts(&self, data: &HistData<'_>) {
        let me = self.me.clone();
        data.on_plot_sized(move |width, height| {
            Self::guarded(&me, |i| {
                let sized = {
                    let history = &mut i.state.borrow_mut().history;
                    let size = (
                        u32::try_from(width).unwrap_or(0),
                        u32::try_from(height).unwrap_or(0),
                    );
                    if let Some(state) = history.state.as_mut() {
                        state.width = size.0;
                    }
                    history.drawn.sized(size)
                };
                if sized {
                    i.render_history();
                }
            });
        });
        let me = self.me.clone();
        data.on_pointed(move |at| {
            Self::guarded(&me, |i| {
                i.history_point(|state| state.point(at.into()));
            });
        });
        let me = self.me.clone();
        data.on_pointer_left(move || {
            Self::guarded(&me, |i| i.history_point(State::pointer_left));
        });
        let me = self.me.clone();
        data.on_pressed(move |at| {
            Self::guarded(&me, |i| i.history_point(|state| state.press(at.into())));
        });
        let me = self.me.clone();
        data.on_dragged(move |at| {
            Self::guarded(&me, |i| {
                i.history_act(|state, now| state.drag(at.into(), now))
            });
        });
        let me = self.me.clone();
        data.on_released(move |at| {
            Self::guarded(&me, |i| i.history_point(|state| state.release(at.into())));
        });
        let me = self.me.clone();
        data.on_zoomed(move |factor, anchor| {
            Self::guarded(&me, |i| {
                i.history_act(|state, now| state.zoom(factor.into(), anchor.into(), now));
            });
        });
        let me = self.me.clone();
        data.on_key(move |key| Self::guarded(&me, |i| i.history_key(key)));
    }
}
