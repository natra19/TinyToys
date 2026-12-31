use super::*;

#[test]
fn a_driver_date_is_written_as_a_day() {
    // 2024-01-01T00:00:00Z
    let bytes = 133_485_408_000_000_000u64.to_le_bytes().to_vec();
    assert_eq!(date(Some(bytes)), Ok("2024-01-01".into()));
    assert_eq!(date(Some(vec![1; 3])), Err(Unavailable::NotReported));
    assert_eq!(date(None), Err(Unavailable::NotReported));
}
