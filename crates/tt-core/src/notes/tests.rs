use super::*;

const TIME: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 26,
    hour: 3,
    minute: 5,
    second: 9,
};

#[test]
fn id_round_trips_and_sorts_by_time() {
    let id = NoteId::new(TIME, 0x00af);
    assert_eq!(id.to_string(), "20261226-030509-00af");
    assert_eq!("20261226-030509-00af".parse(), Ok(id));
    assert_eq!(id.created(), TIME);
    let later = NoteId::new(LocalTime { hour: 4, ..TIME }, 0);
    assert!(later > id);
}

#[test]
fn id_rejects_everything_else() {
    for bad in [
        "",
        "20261226-030509-00AF",
        "20261226-030509-00a",
        "20261226-030509-00af.md",
        "20261326-030509-00af",
        "20261226-240509-00af",
        "20260026-030509-00af",
        "2026122x-030509-00af",
        "20261226_030509-00af",
        "..\\..\\..\\aaaaaaaaaaa",
        "２0261226-030509-00af",
    ] {
        assert_eq!(bad.parse::<NoteId>(), Err(InvalidNoteId), "{bad:?}");
    }
}

#[test]
fn colours_have_stable_keys() {
    for color in NoteColor::ALL {
        assert_eq!(NoteColor::from_key(color.key()), Some(color));
    }
    assert_eq!(NoteColor::default().label(), "Straw");
}

#[test]
fn search_ignores_case_and_diacritics() {
    assert!(matches("Đây là **Ghi chú**", "ghi chu"));
    assert!(matches("Đây", "day"));
    assert!(matches("x", ""));
    assert!(!matches("abc", "abd"));
}
