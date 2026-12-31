//! Keeping the live thumbnails where the window says they go.

use super::*;

impl Inner {
    pub(super) fn on_columns_preview_ready(self: &Rc<Self>, opening: &Rc<Opening>) {
        opening.preview.borrow_mut().mark_settled();
        self.step_columns_frame(opening);
    }

    pub(super) fn step_columns_frame(self: &Rc<Self>, opening: &Rc<Opening>) {
        let now = self.system.now();
        let col_wishes = opening.view.borrow_mut().step_columns_motion(now);
        let crossfading = if opening.revealed.get() && opening.preview.borrow().is_settled() {
            self.sync_columns_thumbnails(opening, &col_wishes, now)
        } else {
            false
        };
        self.update_columns_motion_timer(opening, now, crossfading);
    }

    pub(super) fn update_columns_motion_timer(
        self: &Rc<Self>,
        opening: &Rc<Opening>,
        now: Instant,
        crossfading: bool,
    ) {
        let motion_active = opening.view.borrow().columns_motion_active(now);
        if motion_active || crossfading {
            if !opening.motion_timer.running() {
                let tick = self.later(opening, |inner, opening| {
                    inner.step_columns_frame(opening);
                });
                opening.motion_timer.start(
                    TimerMode::Repeated,
                    Duration::from_millis(MOTION_FRAME_MS),
                    tick,
                );
            }
        } else {
            opening.motion_timer.stop();
        }
    }

    pub(super) fn sync_columns_thumbnails(
        &self,
        opening: &Opening,
        col_wishes: &[ColumnWish],
        now: Instant,
    ) -> bool {
        let Some(handle) = opening.handle.get() else {
            return false;
        };
        let scale = opening.ui.window().scale_factor();
        let now_ms = opening.view.borrow().now_ms(now);
        let fading = opening.preview.borrow_mut().sync_columns(
            col_wishes,
            scale,
            now_ms,
            opening.motion,
            |source, area, opacity| self.system.preview(handle, source, area, scale, opacity),
        );
        self.mark_preview(opening);
        fading
    }

    pub(in crate::switcher) fn show_preview(self: &Rc<Self>, opening: &Rc<Opening>) {
        let Some(handle) = opening.handle.get() else {
            return;
        };
        let scale = opening.ui.window().scale_factor();
        let fade_in = opening.motion && opening.view.borrow().layout_mode() == SwitcherLayout::List;
        let on_fade = self.later(opening, |inner, opening| inner.step_preview_fade(opening));
        opening.preview.borrow_mut().sync(
            fade_in,
            |wish, opacity| {
                self.system
                    .preview(handle, wish.window, wish.area, scale, opacity)
            },
            on_fade,
        );
        self.mark_preview(opening);
    }

    pub(super) fn step_preview_fade(&self, opening: &Opening) {
        let done = opening.preview.borrow_mut().step_fade();
        if done {
            self.mark_preview(opening);
        }
    }

    pub(super) fn mark_preview(&self, opening: &Opening) {
        let preview = opening.preview.borrow();
        let live = preview.is_live();
        let fading = preview.is_fading();
        let live_windows = preview.live_windows();
        let live_column_apps = preview.live_column_apps();
        drop(preview);
        let data = opening.ui.global::<SwitcherData<'_>>();
        data.set_preview_live(live);
        data.set_preview_fading(fading);
        let mut view = opening.view.borrow_mut();
        view.set_live_thumbnails(&live_windows);
        view.set_live_column_apps(&live_column_apps);
    }
}
