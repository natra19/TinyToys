use super::*;
use crate::settings::SwitcherLayout;

fn groups(windows: usize, shape: usize) -> Vec<usize> {
    let mut counts = Vec::new();
    let mut left = windows;
    while left > 0 {
        let size = match shape {
            0 => left,
            1 => 1,
            2 => 3,
            _ => 1 + (counts.len() * 7) % 11,
        }
        .min(left);
        counts.push(size);
        left -= size;
    }
    counts
}

fn overlap(a: RectF, b: RectF) -> bool {
    let apart = |from: f32, size: f32, other: f32, far: f32| {
        from + size <= other + 0.01 || other + far <= from + 0.01
    };
    !apart(a.x, a.width, b.x, b.width) && !apart(a.y, a.height, b.y, b.height)
}

#[test]
fn previews_keep_their_aspect_and_are_centred() {
    let area = rect(12.0, 84.0, 416.0, 200.0);
    let wide = fit_preview(area, 1.0, (1600, 400));
    assert_eq!(
        wide,
        Some(PixelRect {
            x: 12,
            y: 132,
            width: 416,
            height: 104
        })
    );
    let tall = fit_preview(area, 1.5, (500, 1000));
    assert_eq!(
        tall,
        Some(PixelRect {
            x: 255,
            y: 126,
            width: 150,
            height: 300
        })
    );
    assert_eq!(fit_preview(area, 1.0, (0, 10)), None);
}

/// Folded `List` and `Compact`: 0 to 80 windows across 1280 x 720 to 4K at 100 to 200 %.
#[test]
fn folded_list_and_compact_fit_every_screen_scale_and_count_without_overlap() {
    let screens = [
        (1280.0_f32, 720.0_f32),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
    ];
    let scales = [1.0_f32, 1.25, 1.5, 2.0];
    let counts_cases = [0usize, 1, 3, 7, 12, 15, 35, 60, 80];

    for screen in screens {
        for scale in scales {
            let work = (screen.0 / scale, (screen.1 - 48.0) / scale);
            for windows in counts_cases {
                for shape in [0usize, 2, 3] {
                    let counts = groups(windows, shape);
                    for mode in [SwitcherLayout::List, SwitcherLayout::Compact] {
                        let tag = format!("{mode:?} {screen:?}@{scale} w={windows} s={shape}");
                        let frame = Frame::for_layout(mode, work.0, work.1, &counts);
                        assert!(frame.width <= work.0 - 32.0 + 0.01, "w {tag}");
                        assert!(frame.height <= work.1 - 32.0 + 0.01, "h {tag}");
                        if windows == 0 {
                            continue;
                        }
                        let body = frame.body();
                        let mut scroll = Scroll::default();
                        for col in [0, counts.len() / 2, counts.len() - 1] {
                            let max_r = counts[col] - 1;
                            let layout = frame.arrange_folded(
                                &counts,
                                &[col],
                                false,
                                Some((col, max_r)),
                                false,
                                false,
                                &mut scroll,
                            );
                            let folded = layout.folded.expect("folded layout");
                            if mode == SwitcherLayout::List {
                                let pane = folded.pane.expect("preview pane");
                                assert!(
                                    pane.slot.width > 50.0 && pane.slot.height > 40.0,
                                    "pane {tag}: {:?}",
                                    pane.slot
                                );
                                assert!(!overlap(pane.slot, pane.caption), "{tag}");
                            } else {
                                assert!(folded.pane.is_none(), "compact has no pane {tag}");
                            }
                            if frame.kind == Kind::Single {
                                continue;
                            }
                            let mut rects = Vec::new();
                            for app in &folded.apps {
                                // An app with 1 window never unfolds; unfolded multi-window apps
                                // show at most 6 child rows.
                                if app.count == 1 {
                                    assert!(!app.unfolded && app.children.is_empty(), "{tag}");
                                }
                                assert!(
                                    app.children.len() <= MAX_UNFOLDED_ROWS,
                                    "capped at 6 {tag}"
                                );
                                if app.rect.height > 0.0 {
                                    rects.push(app.rect);
                                }
                                for &(_, r) in &app.children {
                                    rects.push(r);
                                }
                                if let Some((mr, _, _)) = app.more {
                                    rects.push(mr);
                                }
                            }
                            for (i, &r) in rects.iter().enumerate() {
                                assert!(
                                    r.x >= 0.0 && r.x + r.width <= frame.width + 0.01,
                                    "in x {tag}"
                                );
                                assert!(
                                    r.y >= body.y - 0.01
                                        && r.y + r.height <= body.y + body.height + 0.01,
                                    "in y {tag}: {r:?} vs {body:?}"
                                );
                                assert!(
                                    !rects[i + 1..].iter().any(|&o| overlap(r, o)),
                                    "no overlap {tag}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn folded_list_hover_keeps_groups_above_pointer_fixed_and_caps_at_six_with_more() {
    let counts = [4, 7, 3, 5];
    let frame = Frame::for_layout(SwitcherLayout::List, 1920.0, 1032.0, &counts);
    let mut scroll = Scroll::default();

    // Initially app 0 is unfolded.
    let before = frame
        .arrange_folded(
            &counts,
            &[0],
            false,
            Some((0, 0)),
            false,
            false,
            &mut scroll,
        )
        .folded
        .unwrap();
    let app2_y_before = before
        .apps
        .iter()
        .find(|a| a.col_index == 2)
        .unwrap()
        .rect
        .y;

    // Hover unfolds app 2 while keeping app 0 (ABOVE pointer) unfolded and pinning scroll.
    let after = frame
        .arrange_folded(
            &counts,
            &[0, 2],
            false,
            Some((2, 0)),
            true,
            true,
            &mut scroll,
        )
        .folded
        .unwrap();
    let app2_y_after = after.apps.iter().find(|a| a.col_index == 2).unwrap().rect.y;
    assert!(
        (app2_y_before - app2_y_after).abs() < 0.01,
        "hovered app line must not move: {app2_y_before} vs {app2_y_after}"
    );

    // App 1 has 7 windows: shows 6 at a time plus "+1 more", scrolling to show row 6.
    let seven = frame
        .arrange_folded(
            &counts,
            &[1],
            false,
            Some((1, 0)),
            false,
            false,
            &mut scroll,
        )
        .folded
        .unwrap();
    let a1 = seven.apps.iter().find(|a| a.col_index == 1).unwrap();
    assert_eq!(a1.children.len(), 6);
    assert_eq!(a1.more.map(|(_, a, b)| (a, b)), Some((0, 1)));

    let seven_end = frame
        .arrange_folded(
            &counts,
            &[1],
            false,
            Some((1, 6)),
            false,
            false,
            &mut scroll,
        )
        .folded
        .unwrap();
    let a1_end = seven_end.apps.iter().find(|a| a.col_index == 1).unwrap();
    assert_eq!(a1_end.first_child, 1);
    assert_eq!(a1_end.children.len(), 6);
    assert_eq!(a1_end.more.map(|(_, a, b)| (a, b)), Some((1, 0)));

    // Search disables folding and lifts the 6-row cap (showing all 7 matching windows of app 1).
    let searched = frame
        .arrange_folded(
            &[7],
            &[],
            true,
            Some((0, 0)),
            false,
            false,
            &mut Scroll::default(),
        )
        .folded
        .unwrap();
    let a1_search = searched.apps.iter().find(|a| a.col_index == 0).unwrap();
    assert!(a1_search.unfolded);
    assert_eq!(a1_search.children.len(), 7);
    assert!(a1_search.more.is_none());
}

#[test]
fn thumbnails_fit_every_screen_scale_and_count_without_overlap() {
    let screens = [
        (1280.0_f32, 720.0_f32),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
    ];
    let scales = [1.0_f32, 1.25, 1.5, 2.0];
    let counts_cases = [1usize, 2, 3, 4, 8, 12, 15, 35, 60, 80];

    for screen in screens {
        for scale in scales {
            let work = (screen.0 / scale, (screen.1 - 48.0) / scale);
            for windows in counts_cases {
                let groups = (windows / 3).max(1);
                let mut counts = vec![windows / groups; groups];
                for c in counts.iter_mut().take(windows % groups) {
                    *c += 1;
                }
                let tag = format!("{screen:?}@{scale} w={windows}");

                let frame = Frame::for_layout(SwitcherLayout::Thumbnails, work.0, work.1, &counts);
                assert!(frame.width <= work.0 - 32.0 + 0.01, "thumb width {tag}");
                assert!(frame.height <= work.1 - 32.0 + 0.01, "thumb height {tag}");
                let body = frame.body();
                let grid = frame.grid.expect("grid metrics");
                let mut scroll = Scroll::default();
                for at in (0..windows)
                    .step_by((windows / 7).max(1))
                    .chain([windows - 1])
                {
                    let layout = frame.arrange(&counts, Some(at), &mut scroll);
                    assert!(layout.pane.is_none(), "{tag}");
                    assert!(
                        at >= layout.first && at < layout.first + layout.rows.len(),
                        "selected {at} visible in {tag}"
                    );
                    assert!(layout.rows.len() <= grid.per_page(), "{tag}");
                    if windows > grid.per_page() {
                        assert!(layout.page.is_some(), "{tag}");
                    }
                    for (i, row) in layout.rows.iter().enumerate() {
                        let r = row.rect;
                        assert!(r.x >= 0.0 && r.x + r.width <= frame.width + 0.01, "{tag}");
                        assert!(
                            r.y >= body.y - 0.01 && r.y + r.height <= body.y + body.height + 0.01,
                            "{tag}"
                        );
                        let slot = row.slot.expect("thumbnail slot");
                        assert!(
                            slot.x >= r.x
                                && slot.y >= r.y
                                && slot.x + slot.width <= r.x + r.width + 0.01
                                && slot.y + slot.height <= r.y + r.height + 0.01,
                            "{tag}"
                        );
                        assert!(
                            !layout.rows[i + 1..].iter().any(|o| overlap(r, o.rect)),
                            "{tag}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn grid_cards_are_larger_with_fewer_windows_and_all_indices_are_reachable_by_arrows() {
    let one = Frame::for_layout(SwitcherLayout::Thumbnails, 1920.0, 1032.0, &[1]);
    let three = Frame::for_layout(SwitcherLayout::Thumbnails, 1920.0, 1032.0, &[1, 1, 1]);
    let twelve = Frame::for_layout(SwitcherLayout::Thumbnails, 1920.0, 1032.0, &[3, 3, 2, 2, 2]);
    let w1 = one.grid.expect("1").card_width;
    let w3 = three.grid.expect("3").card_width;
    let w12 = twelve.grid.expect("12").card_width;
    assert!(w1 > w3 && w3 > w12, "{w1} > {w3} > {w12}");

    for (n, cols) in [(1usize, 1usize), (3, 3), (7, 4), (10, 4), (12, 4), (35, 5)] {
        let flat: Vec<isize> = (1..=n as isize).collect();
        let mut cur = flat[0];
        let mut seen = std::collections::HashSet::from([cur]);
        for _ in 0..n {
            let idx = flat.iter().position(|&id| id == cur).unwrap();
            cur = flat[(idx + 1) % n];
            seen.insert(cur);
        }
        assert_eq!(seen.len(), n, "right visits all {n}");
        if n > cols {
            let top_right = flat[cols - 1];
            let mut down = top_right;
            let rows = n.div_ceil(cols);
            for _ in 0..(rows - 1) {
                down = super::grid::vertical_step(&flat, down, cols, false).unwrap();
            }
            let expected_last = flat[((rows - 1) * cols + (cols - 1)).min(n - 1)];
            assert_eq!(down, expected_last, "n={n} cols={cols}");
            let wrapped = super::grid::vertical_step(&flat, down, cols, false).unwrap();
            assert!(flat[..cols].contains(&wrapped));
            let up = super::grid::vertical_step(&flat, flat[0], cols, true).unwrap();
            assert_eq!(up, flat[(rows - 1) * cols]);
        }
    }
}

#[test]
fn columns_fits_every_screen_scale_and_app_count_with_two_rows_before_paging() {
    let screens = [
        (1280.0_f32, 720.0_f32),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
    ];
    let scales = [1.0_f32, 1.25, 1.5, 2.0];
    let cases: &[(&str, Vec<usize>)] = &[
        ("1w-1a", vec![1]),
        ("3w-3a", vec![1, 1, 1]),
        ("12w-6a", vec![3, 3, 2, 2, 1, 1]),
        ("35w-8a", vec![6, 6, 5, 4, 4, 4, 3, 3]),
        ("20a-2rows", vec![2; 20]),
        ("40w-1a", vec![40]),
        ("40w-40a", vec![1; 40]),
        ("80w-10a", vec![12, 10, 9, 9, 8, 8, 7, 6, 6, 5]),
        ("80w-40a", vec![2; 40]),
    ];

    for screen in screens {
        for scale in scales {
            let work = (screen.0 / scale, (screen.1 - 48.0) / scale);
            for (name, counts) in cases {
                let tag = format!("{screen:?}@{scale} {name}");
                let frame = Frame::for_layout(SwitcherLayout::Columns, work.0, work.1, counts);
                assert!(frame.width <= work.0 - 32.0 + 0.01, "width {tag}");
                assert!(frame.height <= work.1 - 32.0 + 0.01, "height {tag}");
                let m = frame.columns.expect("columns metrics");
                assert!(m.band_rows == 1 || m.band_rows == 2, "at most 2 rows {tag}");
                let body = frame.body();

                if counts.len() == 1 && work.0 >= 1200.0 {
                    assert!(m.wide <= 440.0 + 0.01, "single app not stretched {tag}");
                    assert_eq!(m.slim, 0.0, "no slim width for single app {tag}");
                }

                // On 1920x1080@100%, 20 apps must wrap to 2 rows before paging.
                if *name == "20a-2rows" && (screen.0 - 1920.0).abs() < 1.0 && scale == 1.0 {
                    assert_eq!(m.band_rows, 2, "20 apps uses 2 rows");
                }

                let mut scroll = Scroll::default();
                let last_col = counts.len() - 1;
                for &col in &[0, counts.len() / 2, last_col] {
                    let max_row = counts[col] - 1;
                    for row in [0, max_row / 2, max_row] {
                        let layout =
                            frame.arrange_columns(counts, Some((col, row)), None, &mut scroll);
                        let cl = layout.columns.expect("columns layout");
                        assert_eq!(
                            cl.more_left + cl.columns.len() + cl.more_right,
                            counts.len(),
                            "paging sum {tag}"
                        );
                        assert!(cl.columns.len() <= m.max_visible_cols, "{tag}");
                        let sel_box = cl
                            .columns
                            .iter()
                            .find(|c| c.index == col)
                            .unwrap_or_else(|| panic!("selected col {col} visible in {tag}"));
                        assert!(sel_box.wide, "{tag}");
                        assert!(
                            row >= sel_box.first_row
                                && row < sel_box.first_row + sel_box.rows.len(),
                            "selected row {row} visible in {tag}"
                        );
                        let prev = cl.preview.expect("preview slot");
                        assert!(
                            prev.x >= sel_box.rect.x - 0.01
                                && prev.x + prev.width
                                    <= sel_box.rect.x + sel_box.rect.width + 0.01
                                && prev.y >= sel_box.rect.y - 0.01,
                            "preview inside wide col {tag}"
                        );

                        // Both rows have the exact same height.
                        for (i, cbox) in cl.columns.iter().enumerate() {
                            assert!(
                                (cbox.rect.height - m.band_height).abs() < 0.01,
                                "equal row height {tag}"
                            );
                            assert!(
                                cbox.rect.x >= 0.0
                                    && cbox.rect.x + cbox.rect.width <= frame.width + 0.01,
                                "whole column inside window {tag}: {:?}",
                                cbox.rect
                            );
                            assert!(
                                cbox.rect.y >= body.y - 0.01
                                    && cbox.rect.y + cbox.rect.height
                                        <= body.y + body.height + 0.01,
                                "column inside body {tag}"
                            );
                            // Rows start at the exact same y within each band!
                            if let Some(r0) = cbox.rows.first() {
                                let expected_y = cbox.rect.y + m.rows_top;
                                assert!(
                                    (r0.y - expected_y).abs() < 0.01,
                                    "rows aligned across slim/wide {tag}"
                                );
                            }
                            assert!(
                                !cl.columns[i + 1..]
                                    .iter()
                                    .any(|o| overlap(cbox.rect, o.rect)),
                                "no column overlap {tag}"
                            );
                            for (ri, &r) in cbox.rows.iter().enumerate() {
                                assert!(
                                    r.x >= cbox.rect.x - 0.01
                                        && r.x + r.width <= cbox.rect.x + cbox.rect.width + 0.01
                                        && r.y + r.height <= cbox.rect.y + cbox.rect.height + 0.01,
                                    "row inside col {tag}"
                                );
                                assert!(!overlap(r, prev), "row overlaps preview {tag}");
                                assert!(
                                    !cbox.rows[ri + 1..].iter().any(|&o| overlap(r, o)),
                                    "rows overlap {tag}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Invariant: for 2 to 40 apps (1-row and 2-row), opening ANY visible column from
/// ANY other visible column (same row OR the other row!) strictly contains the horizontal
/// span where it was slim, keeps row `y` identical, and keeps a resting pointer on the exact
/// same column and row.
#[test]
fn columns_resting_pointer_invariant_holds_in_both_rows_for_2_to_40_apps() {
    for apps in 2..=40 {
        let counts: Vec<usize> = (0..apps).map(|i| 1 + (i % 4)).collect();
        for work in [(1280.0, 672.0), (1920.0, 1032.0)] {
            let frame = Frame::for_layout(SwitcherLayout::Columns, work.0, work.1, &counts);
            let m = frame.columns.expect("metrics");
            let shown = apps.min(m.max_visible_cols);

            // Sample old_col from top & bottom bands, and test EVERY visible new_col!
            let mut old_samples = vec![0, shown - 1];
            if shown > 2 {
                old_samples.push(shown / 2);
            }
            for &old_col in &old_samples {
                let mut scroll = Scroll::default();
                let before = frame
                    .arrange_columns(&counts, Some((old_col, 0)), Some(old_col), &mut scroll)
                    .columns
                    .expect("before");

                for new_col in 0..shown {
                    let slim_box = &before.columns[new_col];
                    let mut s2 = scroll;
                    let after = frame
                        .arrange_columns(&counts, Some((new_col, 0)), Some(new_col), &mut s2)
                        .columns
                        .expect("after");
                    let wide_box = &after.columns[new_col];

                    assert_eq!(slim_box.band, wide_box.band, "apps={apps} work={work:?}");
                    assert!(
                        wide_box.rect.x <= slim_box.rect.x + 0.5
                            && wide_box.rect.x + wide_box.rect.width
                                >= slim_box.rect.x + slim_box.rect.width - 0.5,
                        "apps={apps} work={work:?} {old_col}->{new_col}: wide={:?} must contain slim={:?}",
                        wide_box.rect,
                        slim_box.rect
                    );
                    assert_eq!(slim_box.rows.len(), wide_box.rows.len());
                    for (r_idx, (&sr, &wr)) in slim_box.rows.iter().zip(&wide_box.rows).enumerate()
                    {
                        assert!((sr.y - wr.y).abs() < 0.01, "apps={apps} row {r_idx} kept y");
                        let px = sr.x + sr.width * 0.5;
                        let py = sr.y + sr.height * 0.5;
                        assert!(
                            px >= wr.x
                                && px < wr.x + wr.width
                                && py >= wr.y
                                && py < wr.y + wr.height,
                            "apps={apps} {old_col}->{new_col} pointer ({px},{py}) stayed on row {r_idx}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn columns_page_sideways_and_scroll_rows_minimally() {
    let counts = vec![1; 40];
    let frame = Frame::for_layout(SwitcherLayout::Columns, 1920.0, 1032.0, &counts);
    let m = frame.columns.expect("metrics");
    assert_eq!(m.band_rows, 2);
    assert!(m.max_visible_cols < 40 && m.page_bar > 0.0);
    let mut scroll = Scroll::default();
    let first = frame
        .arrange_columns(&counts, Some((0, 0)), None, &mut scroll)
        .columns
        .unwrap();
    assert_eq!(first.more_left, 0);
    assert_eq!(first.more_right, 40 - m.max_visible_cols);
    let mid = frame
        .arrange_columns(&counts, Some((20, 0)), None, &mut scroll)
        .columns
        .unwrap();
    assert!(mid.more_left > 0 && mid.more_right > 0);
    let end = frame
        .arrange_columns(&counts, Some((39, 0)), None, &mut scroll)
        .columns
        .unwrap();
    assert_eq!(end.more_right, 0);
    assert_eq!(end.more_left, 40 - m.max_visible_cols);

    // 40 windows in 1 app: scrolls by whole rows.
    let single = Frame::for_layout(SwitcherLayout::Columns, 1920.0, 1032.0, &[40]);
    let sm = single.columns.expect("metrics");
    assert_eq!(sm.visible_rows, 11);
    let mut rscroll = Scroll::default();
    let mut first_row = |row| {
        single
            .arrange_columns(&[40], Some((0, row)), None, &mut rscroll)
            .columns
            .unwrap()
            .columns[0]
            .first_row
    };
    assert_eq!(first_row(10), 0);
    assert_eq!(first_row(11), 1);
    assert_eq!(first_row(39), 29);
    assert_eq!(first_row(30), 29);
    assert_eq!(first_row(5), 5);
    assert_eq!(first_row(0), 0);
}

#[test]
fn columns_and_folded_tab_caps_and_scrolling() {
    // Columns: 2 windows in col 0 with 40 tabs (selected) and 10 tabs (other).
    // Active window gets at most 8 tabs + more; other window gets at most 3 tabs + more.
    let counts = [2, 2];
    let tab_counts = [vec![40, 10], vec![0, 0]];
    let frame = Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &counts, 2);
    let mut scroll = Scroll::default();
    let cl = frame
        .arrange_columns_with_tabs(
            &counts,
            &tab_counts,
            false,
            Some((0, 0)),
            Some(0),
            &[],
            Some(0),
            false,
            &mut scroll,
        )
        .columns
        .expect("columns");
    let wide = &cl.columns[0];
    assert!(wide.wide);
    // Window 0 (selected, 40 tabs) shows all 8 active tabs + "+32 more" and window 1's row.
    assert_eq!(wide.window_rows.len(), 2);
    assert_eq!(wide.window_tabs[0].0, 0);
    assert_eq!(wide.window_tabs[0].1.rows.len(), 8);
    assert_eq!(wide.window_tabs[0].1.more.unwrap().2, 32);

    // When window 0 has fewer tabs (3), window 1 (other, 10 tabs) shows its 3-tab preview + "+7 more".
    let tab_counts_short = [vec![3, 10], vec![0, 0]];
    let mut scroll_short = Scroll::default();
    let cl_short = frame
        .arrange_columns_with_tabs(
            &counts,
            &tab_counts_short,
            false,
            Some((0, 0)),
            Some(0),
            &[],
            Some(0),
            false,
            &mut scroll_short,
        )
        .columns
        .expect("columns");
    let wide_short = &cl_short.columns[0];
    assert_eq!(wide_short.window_tabs.len(), 2);
    assert_eq!(wide_short.window_tabs[0].1.rows.len(), 3);
    assert!(wide_short.window_tabs[0].1.more.is_none());
    assert_eq!(wide_short.window_tabs[1].1.rows.len(), 3);
    assert_eq!(wide_short.window_tabs[1].1.more.unwrap().2, 7);

    // Stepping to tab 10 scrolls window 0's tab strip cleanly (showing tabs 3..=10).
    let cl2 = frame
        .arrange_columns_with_tabs(
            &counts,
            &tab_counts,
            false,
            Some((0, 0)),
            Some(10),
            &[],
            Some(0),
            false,
            &mut scroll,
        )
        .columns
        .expect("columns");
    let wt0 = &cl2.columns[0].window_tabs[0].1;
    assert_eq!(wt0.rows.len(), 8);
    assert_eq!(wt0.rows[0].tab_index, 3);
    assert_eq!(wt0.rows[7].tab_index, 10);
    assert_eq!(wt0.more.unwrap().1, 3);
    assert_eq!(wt0.more.unwrap().2, 29);

    // List/Compact: only the selected window opens tabs, capped at 6 with "+N more".
    let list_frame = Frame::for_layout_with_tabs(SwitcherLayout::List, 1920.0, 1032.0, &counts, 2);
    let mut fscroll = Scroll::default();
    let fl = list_frame
        .arrange_folded_with_tabs(
            &counts,
            &tab_counts,
            &[0],
            false,
            Some((0, 0)),
            Some(0),
            &[],
            false,
            false,
            &mut fscroll,
        )
        .folded
        .expect("folded");
    assert_eq!(fl.apps[0].window_tabs.len(), 1);
    assert_eq!(fl.apps[0].window_tabs[0].0, 0);
    assert_eq!(fl.apps[0].window_tabs[0].1.rows.len(), 6);
    assert_eq!(fl.apps[0].window_tabs[0].1.more.unwrap().2, 34);
}

#[test]
fn columns_with_tabs_reserves_largest_tab_app_caps_70_percent_and_grows_preview() {
    let counts_1 = [1, 2, 1, 1, 1];
    let counts_2 = [2, 2, 1, 1, 1];

    // Without a browser window, nothing changes compared to `Frame::for_layout`.
    let plain = Frame::for_layout(SwitcherLayout::Columns, 1920.0, 1032.0, &counts_2);
    let zero_tabs =
        Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &counts_2, 0);
    assert_eq!(plain, zero_tabs);

    // 100% (1920x1032): 1 browser window is shorter than 2, both <= 70% of work height,
    // preview grows up to 16:9 of its width and stays <= 45% of column height.
    let f1_100 = Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &counts_1, 1);
    let f2_100 = Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &counts_2, 2);
    let m1 = f1_100.columns.expect("m1");
    let m2 = f2_100.columns.expect("m2");
    assert!(f1_100.height < f2_100.height);
    assert!(f1_100.height <= 1032.0 * 0.70 + 1.0);
    assert!(f2_100.height <= 1032.0 * 0.70 + 1.0);
    assert!(m1.preview_height > plain.columns.unwrap().preview_height);
    assert!(m2.preview_height > plain.columns.unwrap().preview_height);
    for m in [m1, m2] {
        let preview_w = m.wide - 24.0;
        let max_16_9 = (preview_w * 9.0 / 16.0).floor();
        assert!(m.preview_height <= max_16_9 + 0.5);
        assert!(m.preview_height <= m.band_height * 0.45 + 1.0);
    }

    // Rows still begin at the exact same y in slim and wide columns.
    let mut scroll = Scroll::default();
    let cl = f1_100
        .arrange_columns(&counts_1, Some((0, 0)), Some(0), &mut scroll)
        .columns
        .expect("columns");
    let wide_y = cl.columns[0].rows[0].y;
    for col in &cl.columns[1..] {
        assert!((col.rows[0].y - wide_y).abs() < 0.01);
    }

    // 150% on 1080p (1280x688) and 1440p (1706.7x912): height capped at ~70% of work area
    // and preview capped at ~45% of column height and 16:9 width.
    for (w, h) in [(1280.0f32, 688.0f32), (1706.7, 912.0)] {
        for (counts, tab_wins) in [(&counts_1[..], 1usize), (&counts_2[..], 2usize)] {
            let f = Frame::for_layout_with_tabs(SwitcherLayout::Columns, w, h, counts, tab_wins);
            let m = f.columns.expect("metrics");
            assert!(
                f.height <= h * 0.70 + 1.0,
                "{w}x{h} ({tab_wins}w): height {} > 70% of {h}",
                f.height
            );
            assert!(
                m.preview_height <= m.band_height * 0.45 + 1.0,
                "{w}x{h} ({tab_wins}w): preview {} > 45% of band {}",
                m.preview_height,
                m.band_height
            );
            assert!(
                m.preview_height <= ((m.wide - 24.0) * 9.0 / 16.0).floor() + 0.5,
                "{w}x{h} ({tab_wins}w): preview {} exceeds 16:9 for width {}",
                m.preview_height,
                m.wide - 24.0
            );
        }
    }
}
