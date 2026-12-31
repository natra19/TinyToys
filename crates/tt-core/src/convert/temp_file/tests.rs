use super::*;

#[test]
fn name_is_built_from_the_given_time() {
    let time = LocalTime {
        year: 2026,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };
    assert_eq!(
        temp_file_name(FileKind::Png, time),
        "TinyToys_2026-01-02_030405.png"
    );
}

#[test]
fn only_files_older_than_a_day_expire() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    assert!(!is_expired(now - MAX_AGE, now));
    assert!(is_expired(now - MAX_AGE - Duration::from_secs(1), now));
    assert!(!is_expired(now + Duration::from_secs(60), now));
}
