//! Where everything is at one point of the clock.

use super::*;

impl ColumnMotion {
    /// Samples every tracked column's animated rect, preview rect, and preview opacity at `now_ms`.
    #[must_use]
    pub fn sample(&self, now_ms: f64) -> Vec<ColumnPose> {
        let elapsed = (now_ms - self.start_ms).max(0.0);
        if self.settled || elapsed >= self.total_end_ms {
            return self
                .tracks
                .iter()
                .map(|t| ColumnPose {
                    app: t.app,
                    rect: t.end_rect,
                    preview: t.end_preview,
                    preview_opacity: 255,
                })
                .collect();
        }

        let col_u = if self.col_end_ms > self.col_start_ms {
            ((elapsed - self.col_start_ms) / (self.col_end_ms - self.col_start_ms)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let col_e = ease_out_cubic(col_u);

        let open_start = self.col_start_ms + OPEN_PIC_DELAY_MS;
        let open_end = self.col_end_ms + OPEN_PIC_TAIL_MS;
        let open_u = if open_end > open_start {
            ((elapsed - open_start) / (open_end - open_start)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let open_e = ease_in_out_cubic(open_u);

        let close_u = (elapsed / CLOSE_PIC_DURATION_MS).clamp(0.0, 1.0);
        let close_e = ease_out_cubic(close_u);

        self.tracks
            .iter()
            .map(|t| {
                let rect = lerp_rect(t.start_rect, t.end_rect, col_e as f32);
                match t.role {
                    TrackRole::Stationary => {
                        let pic_u = (elapsed / self.total_end_ms.max(1.0)).clamp(0.0, 1.0);
                        let pic_e = ease_in_out_cubic(pic_u);
                        let preview = lerp_rect(t.start_preview, t.end_preview, pic_e as f32);
                        let fade_u = (elapsed / SLIDE_FADE_IN_MS).clamp(0.0, 1.0);
                        let opacity = lerp_u8(t.start_opacity, 255, fade_u);
                        ColumnPose {
                            app: t.app,
                            rect: t.end_rect,
                            preview,
                            preview_opacity: opacity,
                        }
                    }
                    TrackRole::Opening => {
                        let preview = lerp_rect(t.start_preview, t.end_preview, open_e as f32);
                        let opacity = if t.start_opacity == 255 {
                            255
                        } else if elapsed < open_start {
                            t.start_opacity
                        } else {
                            let u = ((elapsed - open_start) / SLIDE_FADE_IN_MS).clamp(0.0, 1.0);
                            lerp_u8(t.start_opacity, 255, u)
                        };
                        ColumnPose {
                            app: t.app,
                            rect,
                            preview,
                            preview_opacity: opacity,
                        }
                    }
                    TrackRole::Closing => {
                        if t.start_opacity == 255 {
                            let preview = lerp_rect(t.start_preview, t.end_preview, close_e as f32);
                            ColumnPose {
                                app: t.app,
                                rect,
                                preview,
                                preview_opacity: 255,
                            }
                        } else {
                            // Previously hidden column that is now closing: keep hidden until
                            // columns settle, then fade in at `end_preview`.
                            if elapsed < self.col_end_ms {
                                ColumnPose {
                                    app: t.app,
                                    rect,
                                    preview: t.start_preview,
                                    preview_opacity: 0,
                                }
                            } else {
                                let u = ((elapsed - self.col_end_ms) / SLIDE_FADE_IN_MS)
                                    .clamp(0.0, 1.0);
                                ColumnPose {
                                    app: t.app,
                                    rect,
                                    preview: t.end_preview,
                                    preview_opacity: lerp_u8(0, 255, u),
                                }
                            }
                        }
                    }
                    TrackRole::SlideVisible => {
                        let preview = lerp_rect(t.start_preview, t.end_preview, col_e as f32);
                        ColumnPose {
                            app: t.app,
                            rect,
                            preview,
                            preview_opacity: 255,
                        }
                    }
                    TrackRole::SlideFade => {
                        if elapsed < SLIDE_FADE_OUT_MS {
                            let u = (elapsed / SLIDE_FADE_OUT_MS).clamp(0.0, 1.0);
                            ColumnPose {
                                app: t.app,
                                rect,
                                preview: t.start_preview,
                                preview_opacity: lerp_u8(t.start_opacity, 0, u),
                            }
                        } else if elapsed < self.col_end_ms {
                            ColumnPose {
                                app: t.app,
                                rect,
                                preview: lerp_rect(t.start_preview, t.end_preview, col_e as f32),
                                preview_opacity: 0,
                            }
                        } else {
                            let u =
                                ((elapsed - self.col_end_ms) / SLIDE_FADE_IN_MS).clamp(0.0, 1.0);
                            ColumnPose {
                                app: t.app,
                                rect,
                                preview: t.end_preview,
                                preview_opacity: lerp_u8(0, 255, u),
                            }
                        }
                    }
                }
            })
            .collect()
    }
}

pub(super) fn ease_out_cubic(t: f64) -> f64 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

pub(super) fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        let p = -2.0 * t + 2.0;
        1.0 - (p * p * p) * 0.5
    }
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(super) fn lerp_rect(a: RectF, b: RectF, t: f32) -> RectF {
    RectF {
        x: lerp(a.x, b.x, t),
        y: lerp(a.y, b.y, t),
        width: lerp(a.width, b.width, t),
        height: lerp(a.height, b.height, t),
    }
}

pub(super) fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    let v = f64::from(a) + (f64::from(b) - f64::from(a)) * t.clamp(0.0, 1.0);
    v.round().clamp(0.0, 255.0) as u8
}
