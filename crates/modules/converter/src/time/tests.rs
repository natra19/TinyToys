use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::*;
use crate::{Answer, Pick, TimeError};

fn now() -> Timestamp {
    "2027-01-01T00:00:00Z".parse().unwrap()
}

fn tz(id: &str) -> TimeZone {
    crate::zone(id).unwrap()
}

fn read(input: &str, zone: &str) -> Result<Answer<InstantReading>, TimeError> {
    read_instant(input, NumberUnit::Auto, None, now(), &tz(zone))
}

fn reading(input: &str, zone: &str) -> InstantReading {
    match read(input, zone) {
        Ok(Answer::Ready(reading)) => reading,
        other => panic!("{input}: {other:?}"),
    }
}

fn value<'a>(outputs: &'a [Output], label: &str) -> &'a str {
    &outputs.iter().find(|o| o.label == label).unwrap().value
}

#[test]
fn a_number_is_read_by_its_digit_count() {
    for input in [
        "1798761600",
        "1798761600000",
        "1798761600000000",
        "1798761600000000000",
    ] {
        let outputs = reading(input, "UTC").outputs;
        assert_eq!(value(&outputs, "ISO 8601 UTC"), "2027-01-01T00:00:00Z");
        assert_eq!(value(&outputs, "Weekday"), "Friday");
        assert_eq!(value(&outputs, "ISO week"), "2026-W53");
        assert_eq!(value(&outputs, "Day of year"), "1");
    }
    assert_eq!(reading("1798761600000", "UTC").read_as, "Unix milliseconds");
    let negative = reading("-86400", "UTC");
    assert_eq!(
        value(&negative.outputs, "ISO 8601 UTC"),
        "1969-12-31T00:00:00Z"
    );
}

#[test]
fn lists_the_outputs_in_order_for_the_local_zone() {
    let outputs = reading("1798761600", "Asia/Kolkata").outputs;
    let labels: Vec<_> = outputs.iter().map(|o| o.label).collect();
    assert_eq!(labels[..4], ["Local", "UTC", "ISO 8601", "ISO 8601 UTC"]);
    assert_eq!(value(&outputs, "Local"), "2027-01-01 05:30:00 UTC+05:30");
    assert_eq!(value(&outputs, "UTC"), "2027-01-01 00:00:00");
    assert_eq!(value(&outputs, "ISO 8601"), "2027-01-01T05:30:00+05:30");
    assert_eq!(
        value(&outputs, "RFC 2822"),
        "Fri, 1 Jan 2027 05:30:00 +0530"
    );
    assert_eq!(value(&outputs, "Unix nanoseconds"), "1798761600000000000");
}

#[test]
fn unix_values_are_floored() {
    let outputs = reading("-0.5", "UTC").outputs;
    assert_eq!(value(&outputs, "Unix seconds"), "-1");
    assert_eq!(value(&outputs, "Unix milliseconds"), "-500");
}

#[test]
fn the_unit_can_be_overridden() {
    let answer = read_instant("1000", NumberUnit::Millis, None, now(), &tz("UTC"));
    let Ok(Answer::Ready(reading)) = answer else {
        panic!("{answer:?}")
    };
    assert_eq!(value(&reading.outputs, "Unix seconds"), "1");
}

#[test]
fn reads_dates_and_rfc_3339() {
    let unix = |input| {
        let reading = reading(input, "UTC");
        value(&reading.outputs, "Unix seconds").to_owned()
    };
    for input in [
        "2027-01-01T09:30:00Z",
        "2027-01-01 09:30",
        "2027-01-01T16:30:00+07:00",
        "2027-01-01T16:30+0700 [Asia/Bangkok]",
        "2027-01-01T09:30:00Z[Asia/Bangkok]",
        "2027-01-01 16:30 [Asia/Bangkok]",
    ] {
        assert_eq!(unix(input), "1798795800", "{input}");
    }
    assert_eq!(unix("2027-01-01"), "1798761600");
    assert_eq!(
        reading("2027-01-01 09:30", "Asia/Bangkok").read_as,
        "local time (Asia/Bangkok)"
    );
    assert_eq!(reading(" NOW ", "UTC").instant, now());
}

#[test]
fn a_gap_and_an_overlap_ask_and_then_answer() {
    for (input, message, labels, instants) in [
        (
            "2027-03-14 02:30",
            "02:30 on 2027-03-14 does not exist in New York City: the clocks skip it. \
             Choose one.",
            ["Use 01:30 (UTC−05:00)", "Use 03:30 (UTC−04:00)"],
            ["2027-03-14T06:30:00Z", "2027-03-14T07:30:00Z"],
        ),
        (
            "2027-11-07 01:30",
            "01:30 on 2027-11-07 happens twice in New York City. Choose one.",
            ["Earlier (UTC−04:00)", "Later (UTC−05:00)"],
            ["2027-11-07T05:30:00Z", "2027-11-07T06:30:00Z"],
        ),
    ] {
        let Ok(Answer::Choose(choice)) = read(input, "America/New_York") else {
            panic!("{input} did not ask")
        };
        assert_eq!(choice.message, message);
        assert_eq!(choice.options.clone().map(|o| o.label), labels);
        for (option, expected) in choice.options.iter().zip(instants) {
            assert_eq!(option.instant.to_string(), expected);
            let answer = read_instant(
                input,
                NumberUnit::Auto,
                Some(option.pick),
                now(),
                &tz("America/New_York"),
            );
            assert!(matches!(answer, Ok(Answer::Ready(r)) if r.instant == option.instant));
        }
    }
}

#[test]
fn reports_each_error_with_the_message_of_the_spec() {
    use TimeError::*;
    for (input, error) in [
        ("tomorrow", Unreadable),
        ("", Unreadable),
        ("١٧٩٨", Unreadable),
        ("2027-1-1", Unreadable),
        ("2027-01-01Z", Unreadable),
        ("12345678901234567890", TooManyDigits),
        ("1798761600000.5", FractionNotAllowed),
        ("2027-02-30", NoSuchDateTime),
        ("2027-01-01 24:00", NoSuchDateTime),
        (
            "2027-01-01 10:00 [Mars/Base]",
            UnknownZone("Mars/Base".into()),
        ),
        (
            "2027-01-01T10:00+01:00[Asia/Bangkok]",
            OffsetMismatch("Asia/Bangkok".into()),
        ),
    ] {
        assert_eq!(read(input, "UTC"), Err(error), "{input}");
    }
    let seconds = read_instant(
        "999999999999999999",
        NumberUnit::Seconds,
        None,
        now(),
        &tz("UTC"),
    );
    assert_eq!(seconds, Err(OutOfRange));
    assert_eq!(
        Unreadable.to_string(),
        "Couldn't read this. Try 1798761600, 2027-01-01 09:30 or 2027-01-01T09:30:00Z."
    );
    assert_eq!(
        UnknownZone("Mars/Base".into()).to_string(),
        "Unknown time zone “Mars/Base”."
    );
}

#[test]
fn the_limits_of_the_years_do_not_panic() {
    for input in [
        "-009999-01-01",
        "-9999-01-03 00:00",
        "9999-12-30 00:00",
        "9999-12-31 23:59:59.999999999",
        "+009999-12-31T23:59:59+25:00",
        "2027-01-01T00:00:00+99:99",
        "-99999999999",
        "-9999999999999999999",
    ] {
        for zone in ["UTC", "Pacific/Kiritimati", "Etc/GMT+12"] {
            let _ = read(input, zone);
        }
    }
    let _ = read(&"9".repeat(100_000), "UTC");
    let _ = read(&format!("2027-01-01 10:00 [{}]", "é".repeat(30)), "UTC");
    let _ = read("2027-01-01 10:00 [", "UTC");
    let _ = read("2027-01-01T1é", "UTC");
}

#[test]
fn says_how_far_away_in_the_nearest_unit() {
    let ago = |seconds: i64| {
        relative(
            Timestamp::from_second(now().as_second() - seconds).unwrap(),
            now(),
        )
    };
    assert_eq!(ago(44), "just now");
    assert_eq!(ago(45), "1 minute ago");
    assert_eq!(ago(44 * 60), "44 minutes ago");
    assert_eq!(ago(45 * 60), "1 hour ago");
    assert_eq!(ago(22 * 3600), "1 day ago");
    assert_eq!(ago(26 * 86_400), "1 month ago");
    assert_eq!(ago(335 * 86_400), "1 year ago");
    assert_eq!(ago(-7200), "in 2 hours");
}

#[test]
fn duration_shows_every_notation() {
    for input in ["90m", "1h30m", "5400", "PT1H30M", "1 h 30 min", "1.5h"] {
        let outputs = duration(input).unwrap();
        assert_eq!(value(&outputs, "Duration"), "1 h 30 min", "{input}");
        assert_eq!(value(&outputs, "ISO 8601"), "PT1H30M");
        assert_eq!(value(&outputs, "Total hours"), "1.5");
        assert_eq!(value(&outputs, "Total seconds"), "5400");
    }
    let outputs = duration("100000").unwrap();
    assert_eq!(value(&outputs, "Duration"), "1 d 3 h 46 min 40 s");
    assert_eq!(value(&outputs, "ISO 8601"), "P1DT3H46M40S");
    assert_eq!(
        value(&duration("2w 250ms").unwrap(), "Duration"),
        "14 d 0.25 s"
    );
    assert_eq!(value(&duration("0").unwrap(), "ISO 8601"), "PT0S");
    assert_eq!(value(&duration("P1W").unwrap(), "Total days"), "7");
}

#[test]
fn duration_refuses_years_months_and_nonsense() {
    for input in ["1y", "2mo", "P1Y", "P1M", "1y 2d"] {
        assert_eq!(duration(input), Err(TimeError::CalendarDuration), "{input}");
    }
    for input in [
        "", "P", "PT", "h", "1x", "-5", "PT1M1H", "1h 30", "1..5h", "٥m",
    ] {
        assert_eq!(duration(input), Err(TimeError::Duration), "{input}");
    }
    for input in ["9".repeat(60), format!("{}w", "9".repeat(30))] {
        assert_eq!(duration(&input), Err(TimeError::DurationRange));
    }
    assert!(duration("1000000000000000").is_ok());
    let _ = duration(&"1h".repeat(100_000));
}

fn between(from: &str, to: &str, zone: &str) -> Difference {
    match difference(from, to, [None, None], &tz(zone)) {
        Ok(Answer::Ready(difference)) => difference,
        other => panic!("{other:?}"),
    }
}

#[test]
fn difference_counts_on_the_calendar_and_in_elapsed_time() {
    let result = between("2027-01-31", "2027-03-01", "UTC");
    assert_eq!(result.note, None);
    assert_eq!(
        value(&result.outputs, "Calendar difference"),
        "1 month, 1 day"
    );
    assert_eq!(value(&result.outputs, "Calendar days"), "29 days");
    assert_eq!(value(&result.outputs, "Weeks and days"), "4 weeks, 1 day");
    assert_eq!(value(&result.outputs, "Total hours"), "696");

    let backwards = between("2027-03-01", "2027-01-31", "UTC");
    assert_eq!(backwards.note, Some("To is before From."));
    assert_eq!(backwards.outputs, result.outputs);

    let spring = between("2027-03-14", "2027-03-15", "America/New_York");
    assert_eq!(value(&spring.outputs, "Total hours"), "23");
    assert_eq!(value(&spring.outputs, "Calendar difference"), "1 day");
}

#[test]
fn difference_asks_about_the_field_that_is_ambiguous() {
    let zone = tz("America/New_York");
    let answer = difference("2027-03-01", "2027-11-07 01:30", [None, None], &zone);
    let Ok(Answer::Choose(choice)) = answer else {
        panic!("{answer:?}")
    };
    assert_eq!(choice.field, 1);
    let picks = [None, Some(Pick::Later)];
    let answer = difference("2027-03-01", "2027-11-07 01:30", picks, &zone);
    assert!(matches!(answer, Ok(Answer::Ready(_))));
    assert_eq!(
        difference("x", "2027-01-01", [None, None], &zone),
        Err(TimeError::DateField)
    );
    assert_eq!(
        difference("2027-01-01Z", "2027-01-01T00:00Z", [None, None], &zone),
        Err(TimeError::DateField)
    );
}

fn added(start: &str, amount: &str, zone: &str) -> Added {
    add_subtract(start, Operation::Add, amount, &tz(zone)).unwrap()
}

#[test]
fn add_limits_to_the_month_end_and_says_so() {
    let result = added("2027-01-31 12:00", "1mo", "UTC");
    assert_eq!(value(&result.outputs, "Local"), "2027-02-28 12:00");
    assert_eq!(value(&result.outputs, "Weekday"), "Sunday");
    assert_eq!(result.notes, ["Limited to the end of the month."]);
    let result = added("2027-01-31 12:00", "1y 2mo 3w 4d 5h 6m 7s", "UTC");
    assert_eq!(value(&result.outputs, "Local"), "2028-04-25 17:06:07");
}

#[test]
fn add_moves_out_of_a_gap_and_takes_the_earlier_of_a_fold() {
    let zone = "America/New_York";
    let gap = added("2027-03-13 02:30", "1d", zone);
    assert_eq!(value(&gap.outputs, "Local"), "2027-03-14 03:30");
    assert_eq!(gap.notes.len(), 1);
    let fold = added("2027-11-06 01:30", "1d", zone);
    assert_eq!(value(&fold.outputs, "ISO 8601 UTC"), "2027-11-07T05:30:00Z");
    assert_eq!(fold.notes.len(), 1);
    // The time part is elapsed time: no question and no note.
    let elapsed = added("2027-03-14 01:30", "1h", zone);
    assert_eq!(value(&elapsed.outputs, "Local"), "2027-03-14 03:30");
    assert!(elapsed.notes.is_empty());
}

#[test]
fn subtract_and_hostile_amounts() {
    let zone = tz("UTC");
    let result = add_subtract("2027-03-01", Operation::Subtract, "1d", &zone).unwrap();
    assert_eq!(value(&result.outputs, "Local"), "2027-02-28 00:00");
    let run = |amount: &str| add_subtract("2027-01-01", Operation::Add, amount, &zone);
    for amount in ["", "1", "1.5h", "1 month", "-1d"] {
        assert_eq!(run(amount), Err(TimeError::Amount), "{amount}");
    }
    for amount in [
        "99999y",
        "999999999mo",
        "999999999999999999999d",
        "9223372036854775807h",
        "9223372036854775807s",
        "9223372036854775807s 1s",
        "8000y",
    ] {
        assert_eq!(run(amount), Err(TimeError::OutOfRange), "{amount}");
    }
}

#[test]
fn a_note_only_names_a_time_the_result_rests_on() {
    let zone = "America/New_York";
    // The skipped or repeated start time is left behind by the date amount.
    for start in ["2027-03-14 02:30", "2027-11-07 01:30"] {
        let result = added(start, "1d", zone);
        assert!(result.notes.is_empty(), "{start}: {:?}", result.notes);
    }
    assert_eq!(added("2027-03-14 02:30", "1h", zone).notes.len(), 1);
}

#[test]
fn the_iso_week_year_is_written_like_other_years() {
    let outputs = reading("-000001-01-01", "UTC").outputs;
    assert_eq!(value(&outputs, "ISO week"), "-0002-W53");
}
