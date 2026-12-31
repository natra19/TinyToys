use super::*;

const NAMES: [&str; 15] = [
    OPEN_TINYTOYS,
    model::QUICK_ACCESS,
    model::CAPTURE,
    model::CAPTURE_WINDOW,
    model::RECORD,
    model::PICK_COLOR,
    model::NEW_NOTE,
    model::PERFORMANCE,
    model::KEEP_AWAKE,
    "Stop recording",
    "Pause recording",
    "Resume recording",
    "Clear collection (2 items)",
    "Restore previous clipboard",
    QUIT,
];

#[test]
fn every_entry_has_a_picture_at_each_scale() {
    for name in NAMES {
        for size in [16, 20, 24, 32] {
            let pixels = paint(name, size, [0, 0, 0]).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(pixels.len(), (size * size * 4) as usize, "{name}");
            // thin strokes at 16 px cover no pixel fully
            assert!(pixels.chunks(4).any(|pixel| pixel[3] > 100), "{name}");
        }
    }
    assert_eq!(paint("Unknown", 16, [0, 0, 0]), None);
}

#[test]
fn icons_take_the_ink_of_the_menu_and_the_logo_keeps_its_colours() {
    let solid = |name| {
        let pixels = paint(name, 64, [10, 20, 30]).expect("painted");
        let found = pixels.chunks(4).find(|pixel| pixel[3] == 255);
        found.map(|pixel| [pixel[2], pixel[1], pixel[0]])
    };
    assert_eq!(solid(QUIT), Some([10, 20, 30]));
    assert_ne!(solid(OPEN_TINYTOYS), Some([10, 20, 30]));
}
