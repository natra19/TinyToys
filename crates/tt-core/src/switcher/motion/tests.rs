use super::*;
use crate::settings::SwitcherLayout;
use crate::switcher::{Frame, Scroll};

fn targets_for(
    frame: &Frame,
    counts: &[usize],
    open_col: usize,
    scroll: &mut Scroll,
) -> Vec<ColumnTarget> {
    let layout = frame.arrange_columns(counts, Some((open_col, 0)), Some(open_col), scroll);
    let cl = layout.columns.expect("columns");
    cl.columns
        .iter()
        .map(|c| ColumnTarget {
            app: c.index,
            rect: c.rect,
            preview: c.preview,
            wide: c.wide,
        })
        .collect()
}

/// Verifies that for every sampled timestamp `t` (every 2 ms), for every column:
/// 1. If visible now (`opacity > 0`), `preview(t)` lies strictly inside `rect(t)`.
/// 2. If visible two frames ago (`t - 34 ms`, or any `lag` in `[0, 34 ms]`),
///    `preview(t - lag)` ALSO lies strictly inside `rect(t)` as painted now.
fn assert_2frame_containment(label: &str, history: &[(f64, Vec<ColumnPose>)]) {
    let eps = 0.5f32;
    for (i, (t_now, poses_now)) in history.iter().enumerate() {
        for pose_now in poses_now {
            if pose_now.preview_opacity > 0 {
                assert!(
                    rect_inside(pose_now.preview, pose_now.rect, -eps),
                    "{label} @{t_now:.0}ms app {}: preview {:?} outside own column {:?}",
                    pose_now.app,
                    pose_now.preview,
                    pose_now.rect
                );
            }
            // Check every prior pose within the 2-frame (34 ms) window!
            for (t_prev, poses_prev) in history[..=i].iter().rev() {
                if t_now - t_prev > LAG_TOLERANCE_MS + 0.01 {
                    break;
                }
                if let Some(pose_prev) = poses_prev.iter().find(|p| p.app == pose_now.app)
                    && pose_prev.preview_opacity > 0
                {
                    assert!(
                        rect_inside(pose_prev.preview, pose_now.rect, -eps),
                        "{label} @{t_now:.0}ms (lag {:.0}ms) app {}: lagged preview {:?} (op={}) outside painted column {:?}",
                        t_now - t_prev,
                        pose_now.app,
                        pose_prev.preview,
                        pose_prev.preview_opacity,
                        pose_now.rect
                    );
                }
            }
        }
    }
}

fn simulate_sequence(
    label: &str,
    work_w: f32,
    work_h: f32,
    counts: &[usize],
    initial_col: usize,
    moves: &[(f64, usize)],
) {
    let frame = Frame::for_layout_with_tabs(SwitcherLayout::Columns, work_w, work_h, counts, 2);
    let mut scroll = Scroll::default();
    let mut motion = ColumnMotion::new();

    let init = targets_for(&frame, counts, initial_col, &mut scroll);
    motion.set_targets(&init, 0.0, false);
    assert!(!motion.is_active(0.0));

    let mut history: Vec<(f64, Vec<ColumnPose>)> = Vec::new();
    // Record 40 ms of settled history before the first move.
    for step in 0..=20 {
        let t = step as f64 * 2.0;
        history.push((t, motion.sample(t)));
    }

    let base = 40.0;
    let mut move_idx = 0usize;
    let last_move_t = moves.last().map_or(0.0, |&(dt, _)| dt);
    let end_t = base + last_move_t + 320.0;
    let mut t = base;
    while t <= end_t {
        while move_idx < moves.len() && t >= base + moves[move_idx].0 - 0.001 {
            let target_col = moves[move_idx].1;
            let tgts = targets_for(&frame, counts, target_col, &mut scroll);
            motion.set_targets(&tgts, t, true);
            move_idx += 1;
        }
        history.push((t, motion.sample(t)));
        t += 2.0;
    }

    assert!(
        !motion.is_active(end_t),
        "{label}: motion must settle cleanly with no lingering timer"
    );
    // Settled poses must match the final layout targets at full opacity.
    let final_col = moves.last().map_or(initial_col, |&(_, c)| c);
    let expected = targets_for(&frame, counts, final_col, &mut scroll);
    let final_poses = motion.sample(end_t);
    for exp in &expected {
        let got = final_poses
            .iter()
            .find(|p| p.app == exp.app)
            .expect("column present");
        assert!(
            rects_close(got.rect, exp.rect),
            "{label}: final rect mismatch"
        );
        assert!(
            rects_close(got.preview, exp.preview),
            "{label}: final preview mismatch"
        );
        assert_eq!(
            got.preview_opacity, 255,
            "{label}: final opacity must be 255"
        );
    }

    assert_2frame_containment(label, &history);
}

#[test]
fn neighbours_first_to_last_both_rows_and_retargets_keep_2frame_containment() {
    let five = [2, 2, 1, 1, 1];
    let ten_two_rows = [2, 2, 1, 1, 1, 2, 1, 1, 1, 1];

    // 1. Neighbours (right and left) at 100% and 150%.
    simulate_sequence("right-neighbour-100", 1920.0, 1032.0, &five, 0, &[(0.0, 1)]);
    simulate_sequence("left-neighbour-100", 1920.0, 1032.0, &five, 2, &[(0.0, 1)]);
    simulate_sequence("right-neighbour-150", 1280.0, 688.0, &five, 0, &[(0.0, 1)]);

    // 2. First to last and last to first (sliding middle columns).
    simulate_sequence("first-to-last-100", 1920.0, 1032.0, &five, 0, &[(0.0, 4)]);
    simulate_sequence("last-to-first-100", 1920.0, 1032.0, &five, 4, &[(0.0, 0)]);

    // 3. Both rows (upper band <-> lower band, and within lower band).
    simulate_sequence(
        "upper-to-lower",
        1920.0,
        1032.0,
        &ten_two_rows,
        0,
        &[(0.0, 5)],
    );
    simulate_sequence(
        "upper-to-lower-diag",
        1920.0,
        1032.0,
        &ten_two_rows,
        1,
        &[(0.0, 8)],
    );
    simulate_sequence(
        "lower-to-upper",
        1920.0,
        1032.0,
        &ten_two_rows,
        7,
        &[(0.0, 2)],
    );

    // 4. Retargets at 30, 60, and 100 ms: onward, back, first-to-last-to-mid, and across rows.
    for rt in [30.0, 60.0, 100.0] {
        simulate_sequence(
            &format!("retarget-onward-{rt:.0}ms"),
            1920.0,
            1032.0,
            &five,
            0,
            &[(0.0, 1), (rt, 2)],
        );
        simulate_sequence(
            &format!("retarget-back-{rt:.0}ms"),
            1920.0,
            1032.0,
            &five,
            0,
            &[(0.0, 1), (rt, 0)],
        );
        simulate_sequence(
            &format!("retarget-far-to-mid-{rt:.0}ms"),
            1920.0,
            1032.0,
            &five,
            0,
            &[(0.0, 4), (rt, 2)],
        );
        simulate_sequence(
            &format!("retarget-two-rows-{rt:.0}ms"),
            1920.0,
            1032.0,
            &ten_two_rows,
            0,
            &[(0.0, 5), (rt, 8)],
        );
    }
}

#[test]
fn neighbour_move_keeps_all_thumbnails_opaque_and_closing_shrinks_ahead() {
    let five = [2, 2, 1, 1, 1];
    let frame = Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &five, 2);
    let mut scroll = Scroll::default();
    let mut motion = ColumnMotion::new();

    let t0 = targets_for(&frame, &five, 0, &mut scroll);
    let t1 = targets_for(&frame, &five, 1, &mut scroll);
    motion.set_targets(&t0, 0.0, false);
    motion.set_targets(&t1, 100.0, true);

    // At 16 ms after trigger: closing column 0's picture has ALREADY started shrinking
    // while column 0's own width hasn't shrunk yet; opening column 1's picture hasn't
    // started growing yet; EVERY column stays at opacity 255!
    let p16 = motion.sample(116.0);
    for p in &p16 {
        assert_eq!(p.preview_opacity, 255, "no column fades on neighbour move");
    }
    assert!(
        p16[0].preview.width < t0[0].preview.width - 5.0,
        "closing picture shrinks first"
    );
    assert!(
        (p16[0].rect.width - t0[0].rect.width).abs() < 0.5,
        "column waits 2 frames before shrinking"
    );
    assert!(
        (p16[1].preview.width - t0[1].preview.width).abs() < 0.5,
        "opening picture waits ~2 frames after column"
    );

    // At col_end (100 + 34 + 130 = 264 ms): columns are settled, opening picture is still
    // finishing its 60 ms ease-in-out tail!
    let p_col_end = motion.sample(264.0);
    assert!(rects_close(p_col_end[1].rect, t1[1].rect));
    assert!(
        p_col_end[1].preview.width < t1[1].preview.width - 1.0,
        "opening picture finishes ~60 ms after column"
    );
    assert!(motion.is_active(264.0));
    assert!(!motion.is_active(325.0));
}

#[test]
fn without_animations_places_everything_immediately() {
    let five = [2, 2, 1, 1, 1];
    let frame = Frame::for_layout_with_tabs(SwitcherLayout::Columns, 1920.0, 1032.0, &five, 2);
    let mut scroll = Scroll::default();
    let mut motion = ColumnMotion::new();
    let t0 = targets_for(&frame, &five, 0, &mut scroll);
    let t4 = targets_for(&frame, &five, 4, &mut scroll);
    motion.set_targets(&t0, 0.0, false);
    motion.set_targets(&t4, 100.0, false);
    assert!(!motion.is_active(100.0));
    let poses = motion.sample(100.0);
    for (p, exp) in poses.iter().zip(&t4) {
        assert!(rects_close(p.rect, exp.rect));
        assert!(rects_close(p.preview, exp.preview));
        assert_eq!(p.preview_opacity, 255);
    }
}
