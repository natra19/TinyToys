//! Single-clock frame-driven motion for the `Columns` layout.
//!
//! One clock drives every column card (`x`, `width`) and every column's preview slot
//! (`x`, `y`, `width`, `height`, `opacity`) together so Slint and DWM thumbnails never drift.
//!
//! 2-frame lag tolerance (34 ms >= 2 frames at 60 Hz):
//! - Closing column: its picture starts shrinking immediately (`0..80 ms`, ease-out), ahead
//!   of and faster than its column (`col_start..col_start + 130 ms`, same ease-out), so the
//!   picture now and where it was 2 frames ago both stay inside the painted column.
//! - Opening column: its picture starts 2 frames (`34 ms`) after the column and finishes
//!   `60 ms` after the column (`ease-in-out`), staying strictly inside the widening column.
//! - Sideways-sliding middle columns: move visibly when their shift fits inside the 2-frame
//!   tolerance; otherwise fade out (`0..16 ms`) two full frames before columns begin moving
//!   (`col_start = 50 ms`), stay hidden while sliding, and fade back in (`col_end..col_end+60`).

mod sample;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use sample::{ease_out_cubic, lerp_rect};

use super::RectF;

/// Nominal 60 Hz frame step (ms) used to drive the frame timer.
pub const MOTION_FRAME_MS: u64 = 16;
/// Two 60 Hz frames (`2 * 16.67 ms`, rounded up) of DWM-vs-Slint compositor tolerance.
pub const LAG_TOLERANCE_MS: f64 = 34.0;
/// Duration of column width/position motion.
const COL_DURATION_MS: f64 = 130.0;
/// Picture delay after columns start moving for an opening column (~2 frames).
const OPEN_PIC_DELAY_MS: f64 = 34.0;
/// Extra picture settle tail after columns finish moving (~60 ms).
const OPEN_PIC_TAIL_MS: f64 = 60.0;
/// Closing picture shrink duration (faster than `COL_DURATION_MS`).
const CLOSE_PIC_DURATION_MS: f64 = 80.0;
/// Fade-out duration for sideways-sliding middle columns before columns begin moving.
const SLIDE_FADE_OUT_MS: f64 = 16.0;
/// Fade-in duration for sideways-sliding middle columns after columns settle.
const SLIDE_FADE_IN_MS: f64 = 60.0;
/// Minimum interior margin (logical px) required when testing visible sideways sliding.
const SLIDE_MARGIN: f32 = 1.0;

/// Settled geometry target for one visible column (keyed by app index in `WindowList::apps`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnTarget {
    pub app: usize,
    pub rect: RectF,
    pub preview: RectF,
    pub wide: bool,
}

/// Live animated pose for one visible column at a point on the single motion clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnPose {
    pub app: usize,
    pub rect: RectF,
    pub preview: RectF,
    /// `0..=255` preview opacity (`255` normally; fades `255 -> 0 -> 255` only for middle
    /// columns whose sideways slide exceeds the 2-frame tolerance).
    pub preview_opacity: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackRole {
    /// Column stays put; picture may still zoom or fade back to 255 (e.g. retarget back).
    Stationary,
    /// Column expands to contain its previous span (`cur_col ⊆ dst_col`).
    Opening,
    /// Column shrinks inside its previous span (`dst_col ⊆ cur_col`).
    Closing,
    /// Sideways shift small enough that moving visibly satisfies the 2-frame tolerance.
    SlideVisible,
    /// Sideways shift or mixed retarget: fades out before columns move, moves hidden, fades in.
    SlideFade,
}

#[derive(Clone, Copy, Debug)]
struct ColumnTrack {
    app: usize,
    role: TrackRole,
    start_rect: RectF,
    end_rect: RectF,
    start_preview: RectF,
    end_preview: RectF,
    start_opacity: u8,
}

/// Single-clock motion state for all currently visible columns.
#[derive(Clone, Debug, Default)]
pub struct ColumnMotion {
    tracks: Vec<ColumnTrack>,
    targets: Vec<ColumnTarget>,
    start_ms: f64,
    col_start_ms: f64,
    col_end_ms: f64,
    total_end_ms: f64,
    settled: bool,
}

impl ColumnMotion {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets all motion state (called when closing).
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.targets.clear();
        self.settled = true;
        self.total_end_ms = 0.0;
    }

    /// Updates targets at `now_ms`. When `animate` is false (or on the first call), snaps
    /// immediately with no active animation. When `targets` are unchanged, preserves any
    /// in-flight motion untouched.
    pub fn set_targets(&mut self, targets: &[ColumnTarget], now_ms: f64, animate: bool) {
        if targets.is_empty() {
            self.clear();
            return;
        }
        if !animate || self.tracks.is_empty() {
            self.snap(targets, now_ms);
            return;
        }
        if targets_match(&self.targets, targets) {
            if now_ms >= self.start_ms + self.total_end_ms {
                self.settled = true;
            }
            return;
        }

        // Snapshot exact current poses at `now_ms` so retargets continue seamlessly.
        let prev: HashMap<usize, ColumnPose> = self
            .sample(now_ms)
            .into_iter()
            .map(|p| (p.app, p))
            .collect();

        // First pass: classify each column to see whether any column needs a sideways
        // fade-out (which adds a 16 ms fade window ahead of the 34 ms lag buffer).
        let mut provisional: Vec<(ColumnTrack, bool)> = Vec::with_capacity(targets.len());
        let mut any_col_moves = false;
        let mut any_needs_fade = false;
        let mut any_pic_moves = false;

        for &target in targets {
            let Some(&cur) = prev.get(&target.app) else {
                // Brand-new column (e.g. paged into view): start settled at its target.
                provisional.push((
                    ColumnTrack {
                        app: target.app,
                        role: TrackRole::Stationary,
                        start_rect: target.rect,
                        end_rect: target.rect,
                        start_preview: target.preview,
                        end_preview: target.preview,
                        start_opacity: 255,
                    },
                    false,
                ));
                continue;
            };

            let col_same = rects_close(cur.rect, target.rect);
            let pic_same = rects_close(cur.preview, target.preview);
            if !col_same {
                any_col_moves = true;
            }
            if !pic_same || cur.preview_opacity < 255 {
                any_pic_moves = true;
            }

            let y_same = (cur.rect.y - target.rect.y).abs() <= 0.5
                && (cur.rect.height - target.rect.height).abs() <= 0.5;
            let role = if col_same {
                TrackRole::Stationary
            } else if y_same
                && contains_x(target.rect, cur.rect)
                && target.rect.width > cur.rect.width + 0.5
            {
                TrackRole::Opening
            } else if y_same
                && contains_x(cur.rect, target.rect)
                && cur.rect.width > target.rect.width + 0.5
            {
                TrackRole::Closing
            } else if y_same
                && cur.preview_opacity == 255
                && slide_fits_2frame(cur.rect, target.rect, cur.preview, target.preview)
            {
                TrackRole::SlideVisible
            } else {
                any_needs_fade = true;
                TrackRole::SlideFade
            };

            // If a column's thumbnail is currently hidden (`opacity == 0`), place its starting
            // preview cleanly inside its current column (or directly at `target.preview` when
            // stationary) so fading back in never starts from an out-of-column hidden rect.
            let start_preview = if cur.preview_opacity == 0 {
                match role {
                    TrackRole::Stationary => target.preview,
                    TrackRole::Opening | TrackRole::Closing => {
                        clamp_rect_inside(cur.preview, cur.rect)
                    }
                    TrackRole::SlideVisible | TrackRole::SlideFade => {
                        clamp_rect_inside(cur.preview, cur.rect)
                    }
                }
            } else {
                cur.preview
            };

            provisional.push((
                ColumnTrack {
                    app: target.app,
                    role,
                    start_rect: cur.rect,
                    end_rect: target.rect,
                    start_preview,
                    end_preview: target.preview,
                    start_opacity: cur.preview_opacity,
                },
                role == TrackRole::SlideFade,
            ));
        }

        if !any_col_moves && !any_pic_moves {
            self.snap(targets, now_ms);
            return;
        }

        let col_start = if !any_col_moves {
            0.0
        } else if any_needs_fade {
            // 16 ms fade-out + 34 ms (2-frame) lag buffer so sliding thumbnails are already
            // transparent two full frames before columns begin moving.
            SLIDE_FADE_OUT_MS + LAG_TOLERANCE_MS
        } else {
            // 34 ms (2-frame) lead-in so closing pictures shrink two full frames ahead of
            // their column and any pre-retarget history flushes before columns move.
            LAG_TOLERANCE_MS
        };
        let col_end = if any_col_moves {
            col_start + COL_DURATION_MS
        } else {
            0.0
        };
        let total_end = if any_col_moves {
            col_end + OPEN_PIC_TAIL_MS
        } else {
            // Stationary column whose picture zooms back out or fades back in.
            OPEN_PIC_TAIL_MS.max(CLOSE_PIC_DURATION_MS)
        };

        self.tracks = provisional.into_iter().map(|(t, _)| t).collect();
        self.targets = targets.to_vec();
        self.start_ms = now_ms;
        self.col_start_ms = col_start;
        self.col_end_ms = col_end;
        self.total_end_ms = total_end;
        self.settled = false;
    }

    fn snap(&mut self, targets: &[ColumnTarget], now_ms: f64) {
        self.tracks = targets
            .iter()
            .map(|&t| ColumnTrack {
                app: t.app,
                role: TrackRole::Stationary,
                start_rect: t.rect,
                end_rect: t.rect,
                start_preview: t.preview,
                end_preview: t.preview,
                start_opacity: 255,
            })
            .collect();
        self.targets = targets.to_vec();
        self.start_ms = now_ms;
        self.col_start_ms = 0.0;
        self.col_end_ms = 0.0;
        self.total_end_ms = 0.0;
        self.settled = true;
    }

    /// True while any column or preview is still animating at `now_ms`.
    #[must_use]
    pub fn is_active(&self, now_ms: f64) -> bool {
        !self.settled && (now_ms - self.start_ms) < self.total_end_ms
    }

    /// Total duration of the current transition in milliseconds (`0.0` when settled).
    #[must_use]
    pub fn total_duration_ms(&self) -> f64 {
        if self.settled { 0.0 } else { self.total_end_ms }
    }
}

fn rects_close(a: RectF, b: RectF) -> bool {
    (a.x - b.x).abs() <= 0.5
        && (a.y - b.y).abs() <= 0.5
        && (a.width - b.width).abs() <= 0.5
        && (a.height - b.height).abs() <= 0.5
}

fn targets_match(a: &[ColumnTarget], b: &[ColumnTarget]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.app == y.app
                && x.wide == y.wide
                && rects_close(x.rect, y.rect)
                && rects_close(x.preview, y.preview)
        })
}

fn contains_x(outer: RectF, inner: RectF) -> bool {
    outer.x <= inner.x + 0.5 && outer.x + outer.width >= inner.x + inner.width - 0.5
}

fn rect_inside(inner: RectF, outer: RectF, margin: f32) -> bool {
    inner.x >= outer.x + margin
        && inner.x + inner.width <= outer.x + outer.width - margin
        && inner.y >= outer.y + margin
        && inner.y + inner.height <= outer.y + outer.height - margin
}

fn clamp_rect_inside(inner: RectF, outer: RectF) -> RectF {
    let w = inner.width.min((outer.width - 2.0).max(1.0));
    let h = inner.height.min((outer.height - 2.0).max(1.0));
    let x = inner.x.clamp(
        outer.x + 1.0,
        (outer.x + outer.width - w - 1.0).max(outer.x + 1.0),
    );
    let y = inner.y.clamp(
        outer.y + 1.0,
        (outer.y + outer.height - h - 1.0).max(outer.y + 1.0),
    );
    RectF {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Tests whether moving a column's picture in lockstep with `col_rect` keeps BOTH `pic(t)`
/// and `pic(t - 34 ms)` strictly inside `col(t)` at every 2 ms step.
fn slide_fits_2frame(start_col: RectF, end_col: RectF, start_pic: RectF, end_pic: RectF) -> bool {
    let mut t = 0.0f64;
    let end = COL_DURATION_MS + LAG_TOLERANCE_MS + 4.0;
    while t <= end {
        let u_now = (t / COL_DURATION_MS).clamp(0.0, 1.0);
        let u_lag = ((t - LAG_TOLERANCE_MS).max(0.0) / COL_DURATION_MS).clamp(0.0, 1.0);
        let col_now = lerp_rect(start_col, end_col, ease_out_cubic(u_now) as f32);
        let pic_now = lerp_rect(start_pic, end_pic, ease_out_cubic(u_now) as f32);
        let pic_lag = lerp_rect(start_pic, end_pic, ease_out_cubic(u_lag) as f32);
        if !rect_inside(pic_now, col_now, SLIDE_MARGIN)
            || !rect_inside(pic_lag, col_now, SLIDE_MARGIN)
        {
            return false;
        }
        t += 2.0;
    }
    true
}
