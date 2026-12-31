//! The size class the window picks for its paint and layout.

use super::super::fake::*;

const COMPACT: i32 = 0;
const REGULAR: i32 = 1;
const WIDE: i32 = 2;

#[test]
fn the_size_class_follows_both_sides() {
    let rig = Rig::testing();
    for (width, height, class) in [
        (960, 640, REGULAR),
        (860, 560, REGULAR),
        (859, 640, COMPACT),
        (960, 559, COMPACT),
        (1600, 500, COMPACT),
        (1280, 640, WIDE),
        (1279, 900, REGULAR),
        (1600, 600, REGULAR),
    ] {
        rig.resize(width, height);
        assert_eq!(
            rig.window.ui().get_size_class(),
            class,
            "{width} x {height}"
        );
    }
}
