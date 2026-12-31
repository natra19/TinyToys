//! Tooltips. They are windows of their own: the bars are too low to hold one.

use slint::ComponentHandle;
use tt_core::capture::Rect;
use tt_ui::{ToolWindow, apply_theme, create_tool_window};

use super::Chromes;
use super::shown::reveal;
use crate::native::OnScreen;
use crate::ui::{
    AnnotatePopupWindow, AnnotateWindow, CountdownWindow, DelayWindow, DiscardWindow, PanelWindow,
    RecordSetupWindow, SelectionWindow, StripWindow, TextWindow, TipWindow, Tips, Tokens,
};

/// Gap between a tooltip and its control, at 100 %.
const TIP_GAP: i32 = 6;

macro_rules! tips_of {
    ($($type:ty),*) => {$(
        impl HasTips for $type {
            fn on_tips(
                &self,
                show: Box<dyn Fn(slint::SharedString, f32, f32)>,
                hide: Box<dyn Fn()>,
            ) {
                let tips = self.global::<Tips<'_>>();
                tips.on_show(show);
                tips.on_hide(hide);
            }
        }
    )*};
}

pub(super) trait HasTips: ComponentHandle + 'static {
    fn on_tips(&self, show: Box<dyn Fn(slint::SharedString, f32, f32)>, hide: Box<dyn Fn()>);
}

tips_of!(
    StripWindow,
    DelayWindow,
    PanelWindow,
    SelectionWindow,
    RecordSetupWindow,
    AnnotateWindow,
    AnnotatePopupWindow,
    TextWindow,
    DiscardWindow,
    CountdownWindow
);

impl Chromes {
    /// Shows and hides the tooltip the window asks for.
    pub(super) fn tips<T: HasTips>(&self, window: &T) {
        let (weak, tip, theme, send) = (
            window.as_weak(),
            self.tip.clone(),
            self.theme,
            self.send.clone(),
        );
        let hidden = self.tip.clone();
        window.on_tips(
            Box::new(move |text, left, width| {
                let Some(owner) = weak.upgrade() else {
                    return;
                };
                let made = create_tool_window(ToolWindow::Inactive, TipWindow::new);
                let Ok(shown) = made else {
                    return;
                };
                apply_theme!(&shown, &theme);
                shown.set_text(text);
                let scale = owner.window().scale_factor();
                let at = owner.window().position();
                let size = |v: f32| (v * scale).round() as i32;
                let (w, h) = (
                    size(shown.get_natural_width()),
                    size(shown.get_natural_height()),
                );
                let place = Rect::from_edges(
                    i64::from(at.x + size(left + width / 2.0) - w / 2),
                    i64::from(at.y - h - size(TIP_GAP as f32)),
                    i64::from(at.x + size(left + width / 2.0) - w / 2 + w),
                    i64::from(at.y - size(TIP_GAP as f32)),
                );
                reveal(&shown, place, &send);
                // the one before is hidden as it goes
                tip.borrow_mut().replace(OnScreen(shown));
            }),
            Box::new(move || {
                drop(hidden.borrow_mut().take());
            }),
        );
    }

    pub(super) fn hide_tip(&self) {
        drop(self.tip.borrow_mut().take());
    }
}
