//! The `Columns` thumbnails: one per column, moved on the motion clock and never registered
//! again while its window stays.

use std::collections::HashSet;

use tt_core::switcher::RectF;

use super::{CROSSFADE_MS, FADE_OPACITIES, Preview};
use crate::system::PreviewHandle;

/// One column's live thumbnail state on the current frame of the single `Columns` clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnWish {
    pub(crate) app: usize,
    /// `None` when the column's window is minimized, off-screen, or absent.
    pub(crate) window: Option<isize>,
    pub(crate) area: RectF,
    /// `0..=255` from `ColumnMotion::sample`.
    pub(crate) opacity: u8,
}

pub(super) struct ColThumb {
    pub(super) window: isize,
    pub(super) area: RectF,
    pub(super) opacity: u8,
    pub(super) handle: Box<dyn PreviewHandle>,
}

#[derive(Default)]
pub(super) struct ColumnSlot {
    pub(super) current: Option<ColThumb>,
    /// Previous window kept opaque underneath during an 80 ms same-column cross-fade.
    pub(super) base: Option<ColThumb>,
    fade_start_ms: Option<f64>,
}

fn update_col_thumb(thumb: &mut ColThumb, area: RectF, scale: f32, opacity: u8) {
    if rect_close(thumb.area, area) && thumb.opacity == opacity {
        return;
    }
    if opacity == 0 {
        thumb.handle.hide();
    } else {
        thumb.handle.update(area, scale, opacity);
    }
    thumb.area = area;
    thumb.opacity = opacity;
}

fn scale_opacity(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

fn crossfade_opacity(u: f64) -> u8 {
    let t = u.clamp(0.0, 1.0);
    // Ease-out from 64 to 255 so the first frame already blends visibly and finishes at 255.
    let inv = 1.0 - t;
    let eased = 1.0 - inv * inv;
    let val = 64.0 + (255.0 - 64.0) * eased;
    val.round().clamp(64.0, 255.0) as u8
}

fn rect_close(a: RectF, b: RectF) -> bool {
    (a.x - b.x).abs() <= 0.1
        && (a.y - b.y).abs() <= 0.1
        && (a.width - b.width).abs() <= 0.1
        && (a.height - b.height).abs() <= 0.1
}

impl Preview {
    /// Snapshot of currently drawn column thumbnails `(app, window, rect, opacity)` for
    /// tests and offline renders.
    #[cfg(test)]
    pub(crate) fn column_snapshots(&self) -> Vec<(usize, isize, RectF, u8)> {
        let mut out = Vec::new();
        for (&app, slot) in &self.columns {
            if let Some(base) = &slot.base
                && base.opacity > 0
            {
                out.push((app, base.window, base.area, base.opacity));
            }
            if let Some(cur) = &slot.current
                && cur.opacity > 0
            {
                out.push((app, cur.window, cur.area, cur.opacity));
            }
        }
        out
    }

    /// Updates all visible `Columns` thumbnails together on the single motion clock.
    ///
    /// - Never drops or re-registers a thumbnail whose window stays in the same column.
    /// - Updates only thumbnails whose rectangle or opacity actually changed.
    /// - When a column switches to another window, cross-fades over 80 ms keeping at most
    ///   one extra (`base`) thumbnail until the new one reaches full opacity.
    ///
    /// Returns `true` while any same-column cross-fade is still in progress.
    pub(crate) fn sync_columns(
        &mut self,
        wishes: &[ColumnWish],
        scale: f32,
        now_ms: f64,
        motion: bool,
        mut make: impl FnMut(isize, RectF, u8) -> Option<Box<dyn PreviewHandle>>,
    ) -> bool {
        self.settled = true;
        self.settle.stop();

        // Remove thumbnails for columns no longer visible (e.g. paged away or filtered out).
        let wanted_apps: HashSet<usize> = wishes.iter().map(|w| w.app).collect();
        self.columns.retain(|app, _| wanted_apps.contains(app));

        let mut any_fading = false;

        for &wish in wishes {
            let slot = self.columns.entry(wish.app).or_default();
            let Some(want_win) = wish.window else {
                // Minimized / off-screen window: drop immediately so stand-in icon shows.
                slot.current = None;
                slot.base = None;
                slot.fade_start_ms = None;
                continue;
            };

            let cur_win = slot.current.as_ref().map(|c| c.window);
            if cur_win == Some(want_win) {
                // Same window: keep the exact same thumbnail handle and update rect/opacity.
                if let Some(start_ms) = slot.fade_start_ms {
                    let u = if motion {
                        ((now_ms - start_ms) / CROSSFADE_MS).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let fade_op = if u >= 1.0 { 255 } else { crossfade_opacity(u) };
                    if let Some(base) = slot.base.as_mut() {
                        update_col_thumb(base, wish.area, scale, wish.opacity);
                    }
                    let eff_op = scale_opacity(wish.opacity, fade_op);
                    if let Some(cur) = slot.current.as_mut() {
                        update_col_thumb(cur, wish.area, scale, eff_op);
                    }
                    if u >= 1.0 {
                        slot.base = None;
                        slot.fade_start_ms = None;
                    } else {
                        any_fading = true;
                    }
                } else if let Some(cur) = slot.current.as_mut() {
                    update_col_thumb(cur, wish.area, scale, wish.opacity);
                }
                continue;
            }

            // Different window in this column!
            if slot.base.as_ref().is_some_and(|b| b.window == want_win) {
                // Stepped back to the base window mid-fade: promote base, drop incoming.
                slot.current = slot.base.take();
                slot.fade_start_ms = None;
                if let Some(cur) = slot.current.as_mut() {
                    update_col_thumb(cur, wish.area, scale, wish.opacity);
                }
                continue;
            }

            if !motion {
                slot.base = None;
                slot.current = None;
                slot.fade_start_ms = None;
                if let Some(handle) = make(want_win, wish.area, wish.opacity) {
                    slot.current = Some(ColThumb {
                        window: want_win,
                        area: wish.area,
                        opacity: wish.opacity,
                        handle,
                    });
                }
                continue;
            }

            // Cross-fade over the existing live picture if this column already had one.
            let had_live = slot.base.is_some() || slot.current.is_some();
            if had_live {
                if slot.base.is_none() {
                    slot.base = slot.current.take();
                } else {
                    // Drop any incomplete incoming fade so at most ONE extra exists.
                    slot.current = None;
                }
                if let Some(base) = slot.base.as_mut() {
                    update_col_thumb(base, wish.area, scale, wish.opacity);
                }
                let eff_op = scale_opacity(wish.opacity, FADE_OPACITIES[0]);
                if let Some(handle) = make(want_win, wish.area, eff_op) {
                    slot.current = Some(ColThumb {
                        window: want_win,
                        area: wish.area,
                        opacity: eff_op,
                        handle,
                    });
                    slot.fade_start_ms = Some(now_ms);
                    any_fading = true;
                } else {
                    // Refused by DWM: clear base too so stand-in icon shows for `want_win`.
                    slot.base = None;
                    slot.fade_start_ms = None;
                }
            } else if let Some(handle) = make(want_win, wish.area, wish.opacity) {
                slot.current = Some(ColThumb {
                    window: want_win,
                    area: wish.area,
                    opacity: wish.opacity,
                    handle,
                });
                slot.fade_start_ms = None;
            }
        }

        any_fading
    }
}
