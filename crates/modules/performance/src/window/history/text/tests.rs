use super::*;

const DAY_2026_12_29: i64 = 1_798_502_400_000;

/// UTC plus the given minutes, from the parts of the date.
fn at_offset(time_ms: i64, minutes: i64) -> Option<LocalTime> {
    let shifted = time_ms + minutes * 60_000;
    let days_since = shifted.div_euclid(DAY_MS);
    let in_day = shifted.rem_euclid(DAY_MS) / 1000;
    // December 2026 and its neighbours are enough
    let (year, month, day) = match days_since - DAY_2026_12_29 / DAY_MS {
        offset @ -28..=2 => (2026, 12, 29 + offset),
        offset => panic!("a day the test does not know: {offset}"),
    };
    Some(LocalTime {
        year,
        month,
        day: u8::try_from(day).ok()?,
        hour: (in_day / 3600) as u8,
        minute: (in_day / 60 % 60) as u8,
        second: (in_day % 60) as u8,
    })
}

fn plus_one(time_ms: i64) -> Option<LocalTime> {
    at_offset(time_ms, 60)
}

/// Clocks go back from UTC+2 to UTC+1 at 01:00 UTC on 29 December.
fn ending_summer(time_ms: i64) -> Option<LocalTime> {
    let change = DAY_2026_12_29 + 3_600_000;
    at_offset(time_ms, if time_ms < change { 120 } else { 60 })
}

const AFTERNOON: i64 = DAY_2026_12_29 + (13 * 3600 + 32 * 60 + 10) * 1000;

#[test]
fn a_moment_has_its_weekday_date_and_time() {
    assert_eq!(moment_time(AFTERNOON, &plus_one), "Tue 29 Dec, 14:32:10");
}

#[test]
fn the_repeated_hour_carries_its_offset() {
    let change = DAY_2026_12_29 + 3_600_000;
    let first = moment_time(change - 1_800_000, &ending_summer);
    let second = moment_time(change + 1_800_000, &ending_summer);
    assert_eq!(first, "Tue 29 Dec, 02:30:00 UTC+02:00");
    assert_eq!(second, "Tue 29 Dec, 02:30:00 UTC+01:00");
    assert_eq!(
        moment_time(AFTERNOON, &ending_summer),
        "Tue 29 Dec, 14:32:10"
    );
}

#[test]
fn a_peak_range_names_the_days_only_when_they_differ() {
    assert_eq!(
        peak_range(AFTERNOON, AFTERNOON + 360_000, &plus_one),
        "Peak of 14:32 to 14:38"
    );
    assert_eq!(
        peak_range(AFTERNOON - DAY_MS, AFTERNOON, &plus_one),
        "Peak of 28 Dec 14:32 to 29 Dec 14:32"
    );
}

#[test]
fn the_axis_says_clock_then_day_and_clock_then_day() {
    assert_eq!(axis_label(AFTERNOON, 3_600_000, &plus_one), "14:32");
    assert_eq!(axis_label(AFTERNOON, 2 * DAY_MS, &plus_one), "Tue 14:32");
    assert_eq!(axis_label(AFTERNOON, 7 * DAY_MS, &plus_one), "29 Dec");
}

fn totals() -> Totals {
    Totals {
        cpu_percent: Some(97.0),
        memory_used_mb: Some(14_438),
        memory_total_mb: Some(16_077),
        disk_active_percent: Some(34.0),
        disk_read_bytes_per_s: Some(9 * MIB),
        disk_write_bytes_per_s: Some(3 * MIB),
        receive_bytes_per_s: Some(1_500_000),
        send_bytes_per_s: Some(175_000),
        gpu_percent: None,
    }
}

#[test]
fn the_totals_are_said_in_lines_and_a_missing_one_is_a_dash() {
    let wide: Vec<String> = totals_lines(&totals(), false)
        .into_iter()
        .flatten()
        .map(|p| format!("{} {}", p.label, p.value))
        .collect();
    assert_eq!(
        wide,
        [
            "CPU 97 %",
            "Memory 14.1 of 15.7 GB",
            "Disk 34 %, read 9 MB/s, write 3 MB/s",
            "Receive 12 Mbps",
            "Send 1.4 Mbps",
            "GPU —",
        ]
    );
    let narrow = totals_lines(&totals(), true);
    assert_eq!(narrow[1][0].value, "34 %, 12 MB/s");
    let marks = Marks {
        high_cpu: true,
        high_memory: false,
    };
    assert!(spoken("Tue", &totals(), marks).ends_with("GPU —, High CPU"));
}

#[test]
fn the_busiest_are_ordered_by_cpu_and_groups_show_their_count() {
    let used = |name: &str, cpu: Option<f32>, memory: u32, count| ProcessUse {
        name: name.into(),
        cpu_percent: cpu,
        memory_mb: Some(memory),
        count,
    };
    let rows = busiest(&[
        used("big.exe", Some(1.0), 4096, 1),
        used("unknown.exe", None, 10, 1),
        used("busy.exe", Some(71.0), 2150, 4),
    ]);
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["busy.exe (4)", "big.exe", "unknown.exe"]);
    assert_eq!(rows[0].label, "busy.exe (4), CPU 71 %, memory 2.1 GB");
    assert_eq!(rows[2].cpu, "—");
}
