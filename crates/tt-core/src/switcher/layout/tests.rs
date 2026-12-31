use super::*;

const FIXTURE: [usize; 8] = [6, 6, 5, 4, 4, 4, 3, 3];

fn size(work: (f32, f32), counts: &[usize]) -> (f32, f32, f32) {
    let frame = Frame::new(work.0, work.1, counts);
    (frame.width, frame.height, frame.pitch)
}

#[test]
fn the_sizes_of_the_design() {
    let small = (1280.0, 672.0);
    let big = (1920.0, 1032.0);
    for (counts, compact, large) in [
        (&[][..], (999.0, 520.0), (1179.0, 520.0)),
        (&[1], (669.0, 558.0), (669.0, 558.0)),
        (&[1, 1, 1], (850.0, 520.0), (850.0, 520.0)),
        (&[3, 3, 2, 2, 1, 1], (999.0, 585.0), (1179.0, 657.0)),
        (&[15], (999.0, 599.0), (1179.0, 734.0)),
        (&FIXTURE, (1239.0, 630.0), (1483.0, 800.0)),
    ] {
        let (width, height, _) = size(small, counts);
        assert_eq!((width, height), compact, "{counts:?} compact");
        let (width, height, _) = size(big, counts);
        assert_eq!((width, height), large, "{counts:?} large");
    }
    let pitches = |counts| (size(small, counts).2, size(big, counts).2);
    assert_eq!(pitches(&[3, 3, 2, 2, 1, 1]), (38.0, 44.0));
    assert_eq!(pitches(&[15]), (33.0, 42.0));
    assert_eq!(pitches(&FIXTURE), (29.0, 38.0));
}

#[test]
fn lanes_and_preview_of_the_design() {
    let frame = Frame::new(1920.0, 1032.0, &FIXTURE);
    let layout = frame.arrange(&FIXTURE, Some(6), &mut Scroll::default());
    assert_eq!((layout.first, layout.rows.len()), (0, 35));
    assert_eq!(layout.rows[0].rect, rect(20.0, 84.0, 425.0, 36.0));
    assert_eq!(layout.rows[17].rect, rect(472.0, 84.0, 425.0, 36.0));
    assert!(!layout.rows[17].rule && layout.rows[6].rule);
    assert_eq!(layout.lane_line, Some(461.0));
    let pane = layout.pane.expect("a preview");
    assert_eq!(pane.line, Some(913.0));
    assert_eq!((pane.slot.x, pane.slot.width), (938.0, 525.0));
    assert!((pane.slot.height - 328.125).abs() < 0.01);

    let twelve = [3, 3, 2, 2, 1, 1];
    let frame = Frame::new(1280.0, 672.0, &twelve);
    let layout = frame.arrange(&twelve, Some(0), &mut Scroll::default());
    assert_eq!(layout.rows[0].rect.width, 463.0);
    assert_eq!(layout.lane_line, None);
    assert_eq!(layout.pane.expect("a preview").slot.width, 455.0);
}

#[test]
fn a_group_is_split_only_when_no_boundary_is_near_halfway() {
    let split = |counts: &[usize]| pack::fit(counts, 29.0, true, 900.0);
    assert_eq!(split(&FIXTURE), Some(17));
    assert_eq!(split(&[10, 10]), Some(10));
    assert_eq!(split(&[30, 2]), Some(16));
    assert_eq!(split(&[2, 30]), Some(16));
    // a tie takes the earlier break
    assert_eq!(split(&[7, 2, 7]), Some(7));
    assert_eq!(pack::fit(&[80], 29.0, true, 500.0), None);
}

#[test]
fn scrolling_moves_only_as_far_as_the_selection() {
    let counts = [80];
    let frame = Frame::new(1280.0, 672.0, &counts);
    let mut scroll = Scroll::default();
    let mut shown = |at| {
        let layout = frame.arrange(&counts, Some(at), &mut scroll);
        (layout.first, layout.rows.len())
    };
    let (first, visible) = shown(0);
    assert_eq!(first, 0);
    assert!(visible < 80);
    assert_eq!(shown(visible - 1).0, 0);
    assert_eq!(shown(visible).0, 1);
    assert_eq!(shown(79).0, 80 - visible);
    assert_eq!(shown(40).0, 40.min(80 - visible));
    assert_eq!(shown(0).0, 0);
}

#[test]
fn filtering_keeps_the_size_and_one_lane_takes_the_whole_list() {
    let frame = Frame::new(1920.0, 1032.0, &FIXTURE);
    let layout = frame.arrange(&[3, 2], Some(0), &mut Scroll::default());
    assert_eq!(layout.lane_line, None);
    assert_eq!(layout.rows[0].rect.width, 877.0);
}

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

/// 0 to 80 windows on screens from 1280 x 720 to 4K at 100 to 200 %.
#[test]
fn every_opening_stays_inside_its_work_area() {
    let screens = [
        (1280, 720),
        (1366, 768),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ];
    for (screen, scale) in screens
        .into_iter()
        .flat_map(|s| [1.0, 1.25, 1.5, 1.75, 2.0].map(|scale| (s, scale)))
    {
        // a taskbar of 48 logical px
        let work = (screen.0 as f32 / scale, screen.1 as f32 / scale - 48.0);
        for windows in 0..=80 {
            for shape in 0..4 {
                let counts = groups(windows, shape);
                check(
                    work,
                    &counts,
                    &format!("{screen:?} {scale} {windows} {shape}"),
                );
            }
        }
    }
}

fn check(work: (f32, f32), counts: &[usize], case: &str) {
    let frame = Frame::new(work.0, work.1, counts);
    assert!(frame.width <= work.0 - 32.0 + 0.01, "{case}");
    assert!(frame.height <= work.1 - 32.0 + 0.01, "{case}");
    let body = frame.body();
    let windows: usize = counts.iter().sum();
    let mut scroll = Scroll::default();
    for at in (0..windows).chain((0..windows).rev().step_by(3)) {
        let layout = frame.arrange(counts, Some(at), &mut scroll);
        let pane = layout.pane.expect("a preview");
        let slot = pane.slot;
        assert!(slot.width > 80.0 && slot.height > 50.0, "{case}: {slot:?}");
        assert!(slot.x >= 0.0 && slot.x + slot.width <= frame.width + 0.01);
        assert!(
            slot.y + slot.height <= body.y + body.height + 0.01,
            "{case}"
        );
        assert!(!overlap(slot, pane.caption), "{case}");
        if frame.kind == Kind::Single {
            continue;
        }
        let shown = at.checked_sub(layout.first);
        assert!(shown.is_some_and(|i| i < layout.rows.len()), "{case}: {at}");
        for (i, row) in layout.rows.iter().enumerate() {
            let r = row.rect;
            assert!(r.width >= 200.0, "{case}: {r:?}");
            assert!(
                r.x >= 0.0 && r.x + r.width <= pane.line.unwrap_or(0.0),
                "{case}"
            );
            assert!(r.y >= body.y - 0.01, "{case}");
            assert!(
                r.y + r.height <= body.y + body.height + 0.01,
                "{case}: {r:?}"
            );
            assert!(
                !layout.rows[i + 1..].iter().any(|o| overlap(r, o.rect)),
                "{case}"
            );
        }
        // scrolling only when both lanes are full
        if layout.rows.len() < windows && frame.dense {
            assert!(layout.lane_line.is_some(), "{case}");
        }
    }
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
