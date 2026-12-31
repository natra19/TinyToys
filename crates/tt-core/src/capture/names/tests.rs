use super::*;

const AT: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 29,
    hour: 14,
    minute: 2,
    second: 5,
};

#[test]
fn a_name_holds_date_and_time() {
    assert_eq!(
        file_name(FileKind::Screenshot, AT, None, "png"),
        "Screenshot 2026-12-29 14-02-05.png"
    );
    assert_eq!(
        file_name(FileKind::Recording, AT, Some("Trip planner"), "mp4"),
        "Recording 2026-12-29 14-02-05 Trip planner.mp4"
    );
}

#[test]
fn hostile_titles_stay_one_harmless_part_of_the_name() {
    let titles = [
        "..\\..\\Windows\\evil",
        "a/b:c*d?e\"f<g>h|i",
        "trailing dots and spaces . . ",
        "line\r\nbreak\tand\u{0}nul\u{7f}",
        "gpj.\u{202E}exe\u{200F}\u{2066}\u{FEFF}",
        "CON",
        "   ",
        "...",
        "Đặt chỗ 👩‍👩‍👧 東京",
    ];
    for title in titles {
        let name = file_name(FileKind::Screenshot, AT, Some(title), "png");
        assert!(name.starts_with("Screenshot 2026-12-29 14-02-05"), "{name}");
        assert!(name.ends_with(".png"), "{name}");
        assert!(
            !name
                .chars()
                .any(|c| "<>:\"/\\|?*".contains(c) || is_hidden(c))
        );
        let stem = name.trim_end_matches(".png");
        assert!(!stem.ends_with(['.', ' ']), "{name:?}");
    }
    assert_eq!(safe_part("   . ", 80), None);
    assert_eq!(safe_part("a \r\n b.. ", 80).as_deref(), Some("a b"));
    assert_eq!(safe_part("gpj.\u{202E}exe", 80).as_deref(), Some("gpj.exe"));
    assert_eq!(safe_part("Đặt 👩‍👩‍👧", 80).as_deref(), Some("Đặt 👩‍👩‍👧"));
}

#[test]
fn device_names_are_disarmed() {
    for name in [
        "CON", "nul", "Aux.txt", "COM1", "lpt9.log", "COM¹", "conout$",
    ] {
        assert_eq!(
            safe_part(name, 80),
            Some(format!("_{name}")),
            "{name} must not stay a device name"
        );
    }
    for name in ["CONSOLE", "COM10", "COM", "nullable"] {
        assert_eq!(safe_part(name, 80).as_deref(), Some(name));
    }
}

#[test]
fn a_long_title_is_cut_between_characters() {
    let family = "👩‍👩‍👧";
    let title = family.repeat(100);
    let cut = safe_part(&title, 80).expect("part");
    assert!(cut.encode_utf16().count() <= 80);
    assert_eq!(cut, family.repeat(10));
    let name = file_name(FileKind::Screenshot, AT, Some(&"x".repeat(5000)), "png");
    assert_eq!(name.len(), "Screenshot 2026-12-29 14-02-05 .png".len() + 80);
}

#[test]
fn a_taken_name_gets_the_next_number() {
    let name = "Screenshot 2026-12-29 14-02-05.png";
    let held = [name, "Screenshot 2026-12-29 14-02-05 (2).png"];
    assert_eq!(free_name("a.png", |_| false).as_deref(), Some("a.png"));
    assert_eq!(
        free_name(name, |n| held.contains(&n)).as_deref(),
        Some("Screenshot 2026-12-29 14-02-05 (3).png")
    );
    assert_eq!(free_name(name, |_| true), None);
    assert_eq!(with_note("r.mp4", "trimmed"), "r (trimmed).mp4");
    assert_eq!(with_note("noext", "2"), "noext (2)");
}
