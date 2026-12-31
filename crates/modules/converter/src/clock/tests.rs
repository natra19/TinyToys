use jiff::civil::datetime;

use super::*;

fn tz(id: &str) -> TimeZone {
    zone(id).unwrap()
}

#[test]
fn writes_offsets_with_a_real_minus_sign() {
    let offset = |seconds| utc_offset(Offset::from_seconds(seconds).unwrap());
    assert_eq!(offset(0), "UTC+00:00");
    assert_eq!(offset(20_700), "UTC+05:45");
    assert_eq!(offset(-12_600), "UTC−03:30");
}

#[test]
fn a_skipped_midnight_is_a_question_too() {
    // Chile moves 00:00 to 01:00 on 2027-09-05.
    let answer = typed(
        datetime(2027, 9, 5, 0, 0, 0, 0),
        &tz("America/Santiago"),
        "Santiago",
        None,
    );
    assert!(matches!(answer, Ok(Answer::Choose(_))), "{answer:?}");
}

#[test]
fn tells_the_bundled_version_and_the_system_zone() {
    assert!(tzdb_version().starts_with("20"), "{}", tzdb_version());
    assert!(system_zone().iana_name().is_some());
}
