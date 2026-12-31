use super::*;

/// A square of `side` pixels, opaque where `solid` says so.
fn square(side: u32, solid: impl Fn(u32, u32) -> bool) -> IconImage {
    let rgba = (0..side * side)
        .flat_map(|at| {
            let alpha = if solid(at % side, at / side) { 255 } else { 0 };
            [10, 20, 30, alpha]
        })
        .collect();
    IconImage {
        width: side,
        height: side,
        rgba,
    }
}

fn edge(x: u32, y: u32) -> bool {
    x == 0 || y == 0 || x == 79 || y == 79
}

#[test]
fn a_small_icon_in_a_frame_is_cut_out() {
    let image = square(80, |x, y| {
        edge(x, y) || ((20..60).contains(&x) && (20..60).contains(&y))
    });
    let cut = unframed(image);
    assert_eq!((cut.width, cut.height), (48, 48));
    assert_eq!(cut.rgba[3], 0);
    assert_eq!(cut.rgba[(24 * 48 + 24) * 4 + 3], 255);
}

#[test]
fn other_icons_are_left_alone() {
    let full = square(80, |_, _| true);
    assert_eq!(unframed(full.clone()), full);
    let plain = square(80, |x, y| (20..60).contains(&x) && (20..60).contains(&y));
    assert_eq!(unframed(plain.clone()), plain);
    let small = square(48, |x, y| x == 0 || y == 0 || x == 47 || y == 47);
    assert_eq!(unframed(small.clone()), small);
}
