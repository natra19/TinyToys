//! Pure geometry for the adaptive TinyToys sidebar and work-area window clamping.
//!
//! All coordinates are in Slint logical pixels except work-area rectangles and non-client insets
//! from Win32/winit, which are in physical pixels.

use tt_win::window_style::Rect;

pub(crate) const PREFERRED_CLIENT: (f32, f32) = (960.0, 720.0);
pub(crate) const MIN_CLIENT: (f32, f32) = (720.0, 480.0);
/// Default non-client frame estimate used only before the native window has an outer rect.
pub(crate) const ESTIMATED_INSETS_96: (i32, i32) = (16, 40);

#[cfg(test)]
pub(crate) mod model {
    pub(crate) const RAIL_THRESHOLD_WIDTH: f32 = 192.0 + 440.0 + 32.0; // 664 px
    pub(crate) const RAIL_WIDTH: f32 = 52.0;
    pub(crate) const SIDEBAR_MIN_WIDTH: f32 = 192.0;
    pub(crate) const SIDEBAR_GROW_START: f32 = 800.0;
    pub(crate) const SIDEBAR_GROW_SPAN: f32 = 168.0;
    pub(crate) const SHORTCUTS_MIN_WIDTH: f32 = 880.0;

    pub(crate) const OUTER_V_PAD: f32 = 4.0;
    pub(crate) const MIN_ROW_HEIGHT: f32 = 28.0;
    pub(crate) const MIN_BAND_HEIGHT: f32 = 4.0;
    pub(crate) const HEADINGS_MIN_HEIGHT: f32 = 620.0;
    pub(crate) const OVERFLOW_GUTTER: f32 = 12.0;
    pub(crate) const REVEAL_MARGIN: f32 = 4.0;

    /// Interpolated sidebar spacing before overflow checks.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub(crate) struct SidebarMetrics {
        pub(crate) row: f32,
        pub(crate) band: f32,
        pub(crate) gap: f32,
        pub(crate) show_headings: bool,
        pub(crate) sidebar_width: f32,
        pub(crate) rail: bool,
        pub(crate) show_shortcuts: bool,
        pub(crate) overflowing: bool,
        pub(crate) gutter: f32,
        pub(crate) app_spacer: f32,
    }

    /// One vertical entry (interactive row or non-interactive group band) in the sidebar sequence.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub(crate) enum SequenceItem {
        Row { natural_height: f32 },
        Band { before_app: bool },
    }

    /// Device-scale-snapped vertical bounds of one sequence entry, in logical pixels.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub(crate) struct SnappedSpan {
        pub(crate) top: f32,
        pub(crate) height: f32,
    }

    impl SnappedSpan {
        pub(crate) fn bottom(self) -> f32 {
            self.top + self.height
        }
    }

    /// Computed layout for the entire sidebar vertical sequence.
    #[derive(Debug, Clone, PartialEq)]
    pub(crate) struct SidebarLayout {
        pub(crate) metrics: SidebarMetrics,
        pub(crate) spans: Vec<SnappedSpan>,
        pub(crate) content_height: f32,
    }

    /// Sidebar width from client width `client_w`, switching to the 52 px rail only under
    /// exceptional work-area constraints (`client_w < 664`).
    pub(crate) fn sidebar_width(client_w: f32) -> (f32, bool) {
        if client_w < RAIL_THRESHOLD_WIDTH {
            (RAIL_WIDTH, true)
        } else {
            let extra = (client_w - SIDEBAR_GROW_START).clamp(0.0, SIDEBAR_GROW_SPAN) / 3.0;
            (SIDEBAR_MIN_WIDTH + extra, false)
        }
    }

    /// Linearly interpolated `(row, band, gap, show_headings)` at client height `client_h`
    /// for the anchors 476, 528, 620 and 700.
    pub(crate) fn interpolate_vertical(client_h: f32) -> (f32, f32, f32, bool) {
        let a = ((client_h - 476.0) / 52.0).clamp(0.0, 1.0);
        let b = ((client_h - 528.0) / 92.0).clamp(0.0, 1.0);
        let c = ((client_h - 620.0) / 80.0).clamp(0.0, 1.0);
        let row = 28.0 + 2.0 * a + 2.0 * b;
        let band = 4.0 + 4.0 * a + 12.0 * b + 8.0 * c;
        let gap = 2.0 * c;
        let show_headings = client_h >= HEADINGS_MIN_HEIGHT;
        (row, band, gap, show_headings)
    }

    /// Rounds a cumulative logical coordinate once at `scale` to land on a whole physical pixel.
    pub(crate) fn snap_boundary(logical: f32, scale: f32) -> f32 {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        (logical * scale).round() / scale
    }

    /// Computes the full vertical layout of the sidebar sequence, rounding cumulative boundaries
    /// once at `scale` (never rounding individual row/band/gap heights independently).
    pub(crate) fn compute_sidebar(
        client_w: f32,
        client_h: f32,
        scale: f32,
        items: &[SequenceItem],
    ) -> SidebarLayout {
        let (raw_w, rail) = sidebar_width(client_w);
        let sidebar_width = snap_boundary(raw_w, scale);
        let show_shortcuts = !rail && client_w >= SHORTCUTS_MIN_WIDTH;

        let min_natural: f32 = 2.0 * OUTER_V_PAD
            + items
                .iter()
                .map(|item| match *item {
                    SequenceItem::Row { natural_height } => natural_height.max(MIN_ROW_HEIGHT),
                    SequenceItem::Band { .. } => MIN_BAND_HEIGHT,
                })
                .sum::<f32>();

        let (row, band, gap, show_headings, overflowing, gutter) = if min_natural > client_h + 0.001
        {
            (
                MIN_ROW_HEIGHT,
                MIN_BAND_HEIGHT,
                0.0,
                false,
                true,
                OVERFLOW_GUTTER,
            )
        } else {
            let (r, b, g, headings) = interpolate_vertical(client_h);
            // If any wrapped row grows past `r` enough that the interpolated layout exceeds `client_h`,
            // fall back to minimum spacing and overflow cleanly.
            let gap_count = items.len().saturating_sub(1) as f32;
            let interp_total: f32 = 2.0 * OUTER_V_PAD
                + gap_count * g
                + items
                    .iter()
                    .map(|item| match *item {
                        SequenceItem::Row { natural_height } => natural_height.max(r),
                        SequenceItem::Band { .. } => b,
                    })
                    .sum::<f32>();
            if interp_total > client_h + 0.01 {
                (
                    MIN_ROW_HEIGHT,
                    MIN_BAND_HEIGHT,
                    0.0,
                    false,
                    true,
                    OVERFLOW_GUTTER,
                )
            } else {
                (r, b, g, headings, false, 0.0)
            }
        };

        let gap_count = items.len().saturating_sub(1) as f32;
        let body_height: f32 = 2.0 * OUTER_V_PAD
            + gap_count * gap
            + items
                .iter()
                .map(|item| match *item {
                    SequenceItem::Row { natural_height } => natural_height.max(row),
                    SequenceItem::Band { .. } => band,
                })
                .sum::<f32>();

        let app_spacer = if overflowing {
            0.0
        } else {
            (client_h - body_height).max(0.0)
        };

        let mut cursor = OUTER_V_PAD;
        let mut spans = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            if idx > 0 {
                cursor += gap;
            }
            if matches!(item, SequenceItem::Band { before_app: true }) {
                cursor += app_spacer;
            }
            let h = match *item {
                SequenceItem::Row { natural_height } => natural_height.max(row),
                SequenceItem::Band { .. } => band,
            };
            let start = snap_boundary(cursor, scale);
            cursor += h;
            let end = snap_boundary(cursor, scale);
            spans.push(SnappedSpan {
                top: start,
                height: (end - start).max(0.0),
            });
        }
        let content_height = snap_boundary(cursor + OUTER_V_PAD, scale);

        SidebarLayout {
            metrics: SidebarMetrics {
                row,
                band,
                gap,
                show_headings,
                sidebar_width,
                rail,
                show_shortcuts,
                overflowing,
                gutter,
                app_spacer,
            },
            spans,
            content_height,
        }
    }

    /// Positive scroll offset that brings `[item_top, item_bottom]` into a viewport of height
    /// `viewport_h` with a 4 px reveal margin, leaving manual browsing alone when already visible.
    /// Oversized items align their start. Caller applies `-offset` to Slint's `content-y`.
    pub(crate) fn reveal_offset(
        current_offset: f32,
        item_top: f32,
        item_bottom: f32,
        viewport_h: f32,
        content_h: f32,
    ) -> f32 {
        let max_offset = (content_h - viewport_h).max(0.0);
        if max_offset <= 0.0 {
            return 0.0;
        }
        let item_h = (item_bottom - item_top).max(0.0);
        let target = if item_h + 2.0 * REVEAL_MARGIN > viewport_h {
            item_top
        } else {
            let lo = item_bottom + REVEAL_MARGIN - viewport_h;
            let hi = item_top - REVEAL_MARGIN;
            current_offset.clamp(lo, hi)
        };
        target.clamp(0.0, max_offset)
    }
}

/// Result of fitting the settings window into the current monitor's work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WorkAreaFit {
    /// Minimum client size in logical px (720x480, relaxed if the work area is smaller).
    pub(crate) min_client: (f32, f32),
    /// New client size in logical px when the current size does not fit; `None` when it fits.
    pub(crate) client: Option<(f32, f32)>,
    /// Clamped outer top-left position in physical px when the outer rect leaves `work`.
    pub(crate) outer_pos: Option<(i32, i32)>,
}

/// Clamps outer bounds to `work` (physical px) using actual non-client `insets` (physical px)
/// at monitor `scale`. Relaxes the affected minimum if `work` is smaller than 720x480, and
/// preserves `current_client` whenever it already fits.
pub(crate) fn fit_window_to_work_area(
    work: Rect,
    scale: f32,
    insets: (i32, i32),
    current_outer_pos: (i32, i32),
    current_client: (f32, f32),
    maximized: bool,
) -> WorkAreaFit {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let inset_w = insets.0.max(0);
    let inset_h = insets.1.max(0);
    let avail_phys_w = (work.width - inset_w).max(1);
    let avail_phys_h = (work.height - inset_h).max(1);
    let avail_w = (avail_phys_w as f32 / scale).floor().max(1.0);
    let avail_h = (avail_phys_h as f32 / scale).floor().max(1.0);

    let min_w = MIN_CLIENT.0.min(avail_w);
    let min_h = MIN_CLIENT.1.min(avail_h);

    if maximized {
        return WorkAreaFit {
            min_client: (min_w, min_h),
            client: None,
            outer_pos: None,
        };
    }

    let target_w = current_client.0.clamp(min_w, avail_w);
    let target_h = current_client.1.clamp(min_h, avail_h);
    let client_changed =
        (target_w - current_client.0).abs() > 0.5 || (target_h - current_client.1).abs() > 0.5;
    let client = client_changed.then_some((target_w, target_h));

    let outer_w = ((target_w * scale).round() as i32 + inset_w).min(work.width.max(1));
    let outer_h = ((target_h * scale).round() as i32 + inset_h).min(work.height.max(1));
    let clamped_x = current_outer_pos
        .0
        .clamp(work.x, work.x + work.width - outer_w);
    let clamped_y = current_outer_pos
        .1
        .clamp(work.y, work.y + work.height - outer_h);
    let outer_pos = ((clamped_x, clamped_y) != current_outer_pos).then_some((clamped_x, clamped_y));

    WorkAreaFit {
        min_client: (min_w, min_h),
        client,
        outer_pos,
    }
}

#[cfg(test)]
mod tests {
    use super::model::*;
    use super::*;

    /// The standard 16 rows + 5 bands of TinyToys (Overview, Quick Access, Quick Switch,
    /// Capture(2), Clipboard & notes(2), Desktop(3), Developer(3), App(3)).
    fn standard_sequence(row_natural: f32) -> Vec<SequenceItem> {
        let row = SequenceItem::Row {
            natural_height: row_natural,
        };
        let band = SequenceItem::Band { before_app: false };
        let app_band = SequenceItem::Band { before_app: true };
        vec![
            row, row, row, // Overview, Quick Access, Quick Switch
            band, row, row, // Capture: Screen Capture, Color Picker
            band, row, row, // Clipboard & notes: Advanced Copy, Desk Notes
            band, row, row, row, // Desktop: Always On Top, Awake, Performance
            band, row, row, row, // Developer: Compare & Format, Converter, HTTP Client
            app_band, row, row, row, // App: Shortcuts, General, About
        ]
    }

    #[test]
    fn anchors_and_one_pixel_neighbors_match_spec() {
        let seq = standard_sequence(0.0);

        // Exact anchors
        let at_476 = compute_sidebar(960.0, 476.0, 1.0, &seq);
        assert!(!at_476.metrics.overflowing);
        assert!((at_476.metrics.row - 28.0).abs() < 1e-4);
        assert!((at_476.metrics.band - 4.0).abs() < 1e-4);
        assert!((at_476.metrics.gap - 0.0).abs() < 1e-4);
        assert!(!at_476.metrics.show_headings);
        assert_eq!(at_476.content_height, 476.0);

        // 475 overflows cleanly with minimum spacing and 12 px gutter
        let at_475 = compute_sidebar(960.0, 475.0, 1.0, &seq);
        assert!(at_475.metrics.overflowing);
        assert_eq!(at_475.metrics.row, 28.0);
        assert_eq!(at_475.metrics.band, 4.0);
        assert_eq!(at_475.metrics.gap, 0.0);
        assert_eq!(at_475.metrics.gutter, 12.0);
        assert_eq!(at_475.metrics.app_spacer, 0.0);
        assert_eq!(at_475.content_height, 476.0);

        // 477 fits and begins interpolating
        let at_477 = compute_sidebar(960.0, 477.0, 1.0, &seq);
        assert!(!at_477.metrics.overflowing);
        assert!(at_477.metrics.row > 28.0);
        assert!(at_477.metrics.band > 4.0);
        assert_eq!(at_477.content_height, 477.0);

        // 480 check from spec: rows ~28.15, bands ~4.31
        let at_480 = compute_sidebar(720.0, 480.0, 1.0, &seq);
        assert!(!at_480.metrics.overflowing);
        assert!((at_480.metrics.row - 28.153847).abs() < 1e-4);
        assert!((at_480.metrics.band - 4.3076925).abs() < 1e-4);
        assert_eq!(at_480.content_height, 480.0);

        // Around 528
        let at_527 = compute_sidebar(960.0, 527.0, 1.0, &seq);
        let at_528 = compute_sidebar(960.0, 528.0, 1.0, &seq);
        let at_529 = compute_sidebar(960.0, 529.0, 1.0, &seq);
        assert!(at_527.metrics.row < 30.0 && at_527.metrics.band < 8.0);
        assert!((at_528.metrics.row - 30.0).abs() < 1e-4);
        assert!((at_528.metrics.band - 8.0).abs() < 1e-4);
        assert!(!at_528.metrics.show_headings);
        assert!(at_529.metrics.row > 30.0 && at_529.metrics.band > 8.0);

        // Around 620: rule becomes heading only at 620, keeping computed band size
        let at_619 = compute_sidebar(960.0, 619.0, 1.0, &seq);
        let at_620 = compute_sidebar(960.0, 620.0, 1.0, &seq);
        let at_621 = compute_sidebar(960.0, 621.0, 1.0, &seq);
        assert!(!at_619.metrics.show_headings);
        assert!(at_620.metrics.show_headings);
        assert!((at_620.metrics.row - 32.0).abs() < 1e-4);
        assert!((at_620.metrics.band - 20.0).abs() < 1e-4);
        assert!((at_620.metrics.gap - 0.0).abs() < 1e-4);
        assert!(at_621.metrics.show_headings && at_621.metrics.gap > 0.0);

        // Around 700: extra space above 700 goes ONLY into the spacer before App
        let at_699 = compute_sidebar(960.0, 699.0, 1.0, &seq);
        let at_700 = compute_sidebar(960.0, 700.0, 1.0, &seq);
        let at_701 = compute_sidebar(960.0, 701.0, 1.0, &seq);
        assert!(at_699.metrics.gap < 2.0 && at_699.metrics.app_spacer == 0.0);
        assert!((at_700.metrics.row - 32.0).abs() < 1e-4);
        assert!((at_700.metrics.band - 28.0).abs() < 1e-4);
        assert!((at_700.metrics.gap - 2.0).abs() < 1e-4);
        assert!((at_700.metrics.app_spacer - 0.0).abs() < 1e-4);
        assert!((at_701.metrics.app_spacer - 1.0).abs() < 1e-4);
    }

    #[test]
    fn every_height_from_476_to_1000_is_monotonic_non_overlapping_and_exact_at_all_scales() {
        let seq = standard_sequence(0.0);
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let mut prev_row = 0.0_f32;
            let mut prev_band = 0.0_f32;
            let mut prev_gap = 0.0_f32;
            for h in 476..=1000 {
                let hf = h as f32;
                let layout = compute_sidebar(960.0, hf, scale, &seq);
                assert!(!layout.metrics.overflowing, "h={h} scale={scale}");
                assert!(layout.metrics.row >= prev_row - 1e-5);
                assert!(layout.metrics.band >= prev_band - 1e-5);
                assert!(layout.metrics.gap >= prev_gap - 1e-5);
                prev_row = layout.metrics.row;
                prev_band = layout.metrics.band;
                prev_gap = layout.metrics.gap;

                // Total content height stays within 1 physical pixel of client height (no cumulative drift)
                let tol = 1.0 / scale + 1e-4;
                assert!(
                    (layout.content_height - hf).abs() <= tol,
                    "h={h} scale={scale}: got {} expected {hf} (tol {tol})",
                    layout.content_height,
                );

                // Every span is positive, non-overlapping, and lands on exact device pixels
                let mut prev_bottom = 0.0_f32;
                for span in &layout.spans {
                    assert!(span.height > 0.0, "h={h} scale={scale}");
                    assert!(
                        span.top >= prev_bottom - 1e-4,
                        "overlap at h={h} scale={scale}: {} < {}",
                        span.top,
                        prev_bottom
                    );
                    assert!((span.top * scale - (span.top * scale).round()).abs() < 1e-3);
                    assert!((span.bottom() * scale - (span.bottom() * scale).round()).abs() < 1e-3);
                    prev_bottom = span.bottom();
                }
                assert!(prev_bottom <= layout.content_height + 1e-4);
            }
        }
    }

    #[test]
    fn width_interpolation_and_exceptional_rail_match_spec() {
        assert_eq!(sidebar_width(600.0), (52.0, true));
        assert_eq!(sidebar_width(663.0), (52.0, true));
        assert_eq!(sidebar_width(664.0), (192.0, false));
        assert_eq!(sidebar_width(720.0), (192.0, false));
        assert_eq!(sidebar_width(800.0), (192.0, false));
        assert!((sidebar_width(960.0).0 - (192.0 + 160.0 / 3.0)).abs() < 1e-4);
        assert_eq!(sidebar_width(968.0), (248.0, false));
        assert_eq!(sidebar_width(1400.0), (248.0, false));

        let seq = standard_sequence(0.0);
        assert!(
            !compute_sidebar(879.0, 720.0, 1.0, &seq)
                .metrics
                .show_shortcuts
        );
        assert!(
            compute_sidebar(880.0, 720.0, 1.0, &seq)
                .metrics
                .show_shortcuts
        );
        assert!(
            !compute_sidebar(600.0, 720.0, 1.0, &seq)
                .metrics
                .show_shortcuts
        );
    }

    #[test]
    fn overflow_triggers_for_short_window_and_for_large_wrapped_text() {
        // 420 px stress case overflows by 56 px (476 - 420)
        let normal = standard_sequence(0.0);
        let stress = compute_sidebar(960.0, 420.0, 1.0, &normal);
        assert!(stress.metrics.overflowing);
        assert_eq!(stress.content_height, 476.0);
        assert_eq!(stress.metrics.gutter, 12.0);
        assert_eq!(stress.metrics.app_spacer, 0.0);

        // Large text (44 px natural height per row) overflows even at 720 px height
        let large_text = standard_sequence(44.0);
        let layout = compute_sidebar(960.0, 720.0, 1.0, &large_text);
        assert!(layout.metrics.overflowing);
        assert_eq!(layout.metrics.band, 4.0);
        assert_eq!(layout.metrics.gap, 0.0);
        assert_eq!(layout.metrics.gutter, 12.0);
        assert_eq!(layout.metrics.app_spacer, 0.0);
        assert_eq!(layout.content_height, 8.0 + 16.0 * 44.0 + 5.0 * 4.0);

        // Single wrapped row (60 px) at 490 px height pushes total past 490 -> triggers overflow
        let mut one_wrapped = standard_sequence(0.0);
        one_wrapped[14] = SequenceItem::Row {
            natural_height: 60.0,
        };
        let wrapped = compute_sidebar(960.0, 490.0, 1.0, &one_wrapped);
        assert!(wrapped.metrics.overflowing);
        assert_eq!(wrapped.spans[14].height, 60.0);
    }

    #[test]
    fn reveal_offset_keeps_4px_margin_and_handles_oversized_rows() {
        // Already visible: keep current scroll position
        assert_eq!(reveal_offset(20.0, 40.0, 68.0, 420.0, 476.0), 20.0);
        // Below viewport: scroll down just enough for 4 px bottom margin
        assert_eq!(reveal_offset(0.0, 400.0, 428.0, 420.0, 476.0), 12.0);
        // Above viewport: scroll up just enough for 4 px top margin
        assert_eq!(reveal_offset(56.0, 20.0, 48.0, 420.0, 476.0), 16.0);
        // Clamped to [0, max_offset]
        assert_eq!(reveal_offset(50.0, 0.0, 28.0, 420.0, 476.0), 0.0);
        assert_eq!(reveal_offset(0.0, 444.0, 472.0, 420.0, 476.0), 56.0);
        // Oversized row aligns its start
        assert_eq!(reveal_offset(0.0, 50.0, 500.0, 420.0, 600.0), 50.0);
    }

    #[test]
    fn work_area_fit_clamps_relaxes_minimums_and_preserves_restored_size() {
        // 1366x768 @ 125% (work area ~1366x708 physical -> 1092x566 logical)
        let work_1366_125 = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 708,
        };
        let fit = fit_window_to_work_area(
            work_1366_125,
            1.25,
            (20, 50),
            (100, 100),
            PREFERRED_CLIENT,
            false,
        );
        assert_eq!(fit.min_client, (720.0, 480.0));
        assert_eq!(fit.client, Some((960.0, 526.0)));
        // Outer height = round(526 * 1.25) + 50 = 658 + 50 = 708 -> clamped y = 0
        assert_eq!(fit.outer_pos, Some((100, 0)));

        // Restored size that already fits stays untouched
        let restored = fit_window_to_work_area(
            work_1366_125,
            1.25,
            (20, 50),
            (40, 20),
            (840.0, 500.0),
            false,
        );
        assert_eq!(restored.client, None);
        assert_eq!(restored.outer_pos, None);

        // Exceptional small work area relaxes affected minimums below 720x480
        let tiny_work = Rect {
            x: 0,
            y: 0,
            width: 640,
            height: 460,
        };
        let tiny =
            fit_window_to_work_area(tiny_work, 1.0, (16, 40), (0, 0), PREFERRED_CLIENT, false);
        assert_eq!(tiny.min_client, (624.0, 420.0));
        assert_eq!(tiny.client, Some((624.0, 420.0)));

        // Maximized window updates minimum only, does not resize or reposition
        let max_fit =
            fit_window_to_work_area(tiny_work, 1.0, (16, 40), (-8, -8), (640.0, 460.0), true);
        assert_eq!(max_fit.min_client, (624.0, 420.0));
        assert_eq!(max_fit.client, None);
        assert_eq!(max_fit.outer_pos, None);
    }
}
