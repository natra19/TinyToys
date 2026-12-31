use super::*;

fn p(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn r(left: i64, top: i64, right: i64, bottom: i64) -> Rect {
    Rect::from_edges(left, top, right, bottom)
}

#[test]
fn a_drag_gives_the_same_selection_in_every_direction() {
    let wanted = r(-10, -5, 11, 8);
    for (a, b) in [
        (p(-10, -5), p(10, 7)),
        (p(10, 7), p(-10, -5)),
        (p(10, -5), p(-10, 7)),
        (p(-10, 7), p(10, -5)),
    ] {
        assert_eq!(Rect::spanning(a, b), wanted);
    }
    assert_eq!(Rect::spanning(p(3, 3), p(3, 3)), r(3, 3, 4, 4));
}

#[test]
fn moving_stays_inside_and_keeps_the_size() {
    let bounds = r(-1920, -200, 1920, 1080);
    let selection = r(-100, 0, 100, 50);
    assert_eq!(
        selection.translated(-5000, 0).clamped_into(bounds),
        r(-1920, 0, -1720, 50)
    );
    assert_eq!(
        selection.translated(5000, 5000).clamped_into(bounds),
        r(1720, 1030, 1920, 1080)
    );
    assert_eq!(r(0, 0, 9000, 10).clamped_into(bounds).width, 3840);
}

#[test]
fn every_handle_moves_only_its_own_edges() {
    let bounds = r(-500, -500, 500, 500);
    let start = r(-100, -100, 100, 100);
    let to = p(-150, 150);
    let wanted = [
        (Handle::TopLeft, r(-150, 100, 100, 151)),
        (Handle::Top, r(-100, 100, 100, 151)),
        (Handle::Left, r(-150, -100, 100, 100)),
        (Handle::Bottom, r(-100, -100, 100, 151)),
        (Handle::BottomLeft, r(-150, -100, 100, 151)),
        (Handle::Right, r(-150, -100, -100, 100)),
    ];
    for (handle, rect) in wanted {
        assert_eq!(start.resized(handle, to, bounds, 1), rect, "{handle:?}");
    }
}

#[test]
fn a_resize_never_goes_below_the_minimum_or_out_of_bounds() {
    let bounds = r(0, 0, 300, 300);
    let start = r(100, 100, 200, 200);
    for handle in Handle::ALL {
        for to in [p(-9999, -9999), p(9999, 9999), p(100, 100), p(199, 199)] {
            let got = start.resized(handle, to, bounds, 20);
            assert!(got.width >= 20 && got.height >= 20, "{handle:?} {to:?}");
            assert_eq!(got.intersect(bounds), Some(got), "{handle:?} {to:?}");
        }
    }
    // Against the edge the minimum is taken from the other side.
    let at_edge = r(290, 0, 300, 50).resized(Handle::Left, p(299, 0), bounds, 40);
    assert_eq!(at_edge, r(260, 0, 300, 50));
}

#[test]
fn keys_move_the_bottom_right_edge() {
    let bounds = r(-100, -100, 100, 100);
    let start = r(-50, -50, 0, 0);
    assert_eq!(start.grown(1, 10, bounds, 1), r(-50, -50, 1, 10));
    assert_eq!(start.grown(-500, -500, bounds, 8), r(-50, -50, -42, -42));
    assert_eq!(start.grown(500, 500, bounds, 1), r(-50, -50, 100, 100));
}

#[test]
fn small_selections_have_corner_handles_only() {
    let big = r(0, 0, 200, 200);
    assert_eq!(big.handle_at(p(100, 0), 5, 64), Some(Handle::Top));
    assert_eq!(big.handle_at(p(203, 196), 5, 64), Some(Handle::BottomRight));
    let low = r(0, 0, 200, 40);
    assert_eq!(low.handle_at(p(100, 0), 5, 64), None);
    assert_eq!(low.handle_at(p(0, 39), 5, 64), Some(Handle::BottomLeft));
}

#[test]
fn a_selection_is_split_between_monitors_left_of_and_above_the_primary() {
    let monitors = [r(0, 0, 1920, 1080), r(-2560, -360, 0, 1080)];
    assert_eq!(monitors_bounds(&monitors), Some(r(-2560, -360, 1920, 1080)));
    assert_eq!(
        monitor_pieces(r(-10, -20, 10, 20), &monitors),
        [(0, r(0, 0, 10, 20)), (1, r(-10, -20, 0, 20))]
    );
    assert_eq!(monitor_at(p(-1, 0), &monitors), Some(1));
    assert_eq!(monitor_at(p(0, 0), &monitors), Some(0));
    // On no monitor: the gap above the primary.
    assert_eq!(monitor_at(p(500, -100), &monitors), Some(0));
    assert_eq!(monitor_at(p(0, 0), &[]), None);
}

#[test]
fn lengths_scale_with_the_monitor() {
    assert_eq!(scale_px(10, 100), 10);
    assert_eq!(scale_px(5, 150), 8);
    assert_eq!(scale_px(1, 25), 1);
}
