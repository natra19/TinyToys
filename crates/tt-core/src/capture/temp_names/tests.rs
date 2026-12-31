use super::*;
use crate::capture::names::{FileKind, Stamp, file_name, with_note};

#[test]
fn the_files_this_feature_makes_are_recognised() {
    let at = Stamp {
        year: 2026,
        month: 12,
        day: 29,
        hour: 14,
        minute: 20,
        second: 5,
    };
    let name = file_name(FileKind::Screenshot, at, None, "png");
    assert!(is_temp_file(&name));
    assert!(is_temp_file(&with_note(&name, "2")));
    assert!(is_temp_file(".tinytoys-capture-a1B2c3.tmp"));
    assert!(is_temp_file(".tinytoys-gif-a1B2c3.frames"));
    assert!(is_temp_file(".tinytoys-preview-12-345.mp4"));
}

#[test]
fn other_files_are_not() {
    for name in [
        "notes.txt",
        "Screenshot.png",
        "Screenshot 2026-12-29 14-20-05.jpg",
        "Screenshot 2026-12-29 14-20-05 mine.png",
        "Screenshot 2026-12-29 14-20-05 ().png",
        "Screenshot 2026-12-29 14-20-0x.png",
        "Screenshot ảnh chụp màn hình.png",
        ".tinytoys-capture-a1.png",
        ".tinytoys-gif-a1.tmp",
        "",
    ] {
        assert!(!is_temp_file(name), "{name}");
    }
}
