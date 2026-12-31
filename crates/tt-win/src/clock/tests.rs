use std::time::{Duration, UNIX_EPOCH};

use super::*;

#[test]
fn a_time_is_expressed_in_the_local_zone() {
    // 2026-06-15 12:00:30 UTC: no zone moves this out of June or changes the seconds
    let time = local_time(UNIX_EPOCH + Duration::from_secs(1_781_524_830)).expect("in range");
    assert_eq!((time.year, time.month, time.second), (2026, 6, 30));
}
