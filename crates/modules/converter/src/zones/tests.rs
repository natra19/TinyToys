use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::*;
use crate::{Answer, TimeError};

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn place(name: &str, zone: &str) -> Place {
    Place {
        name: name.to_owned(),
        zone: zone.to_owned(),
    }
}

fn places(list: &[(&str, &str)]) -> Places {
    let list = list.iter().map(|(n, z)| place(n, z)).collect();
    Places::from_stored(list, 0, &TimeZone::UTC)
}

fn names(places: &Places) -> Vec<&str> {
    places.list().iter().map(|p| p.name.as_str()).collect()
}

#[test]
fn first_run_is_the_system_city_london_and_new_york() {
    let system = crate::zone("Asia/Tokyo").unwrap();
    let list = Places::from_stored(Vec::new(), 7, &system);
    assert_eq!(names(&list), ["Tokyo", "London", "New York City"]);
    assert_eq!(list.home_index(), 0);
    let london = Places::first_run(&crate::zone("Europe/London").unwrap());
    assert_eq!(names(&london), ["London", "New York City"]);
}

#[test]
fn stored_values_are_validated() {
    let mut stored = vec![
        place("Nowhere", "Mars/Base"),
        place("", "UTC"),
        place("Tokyo", "Asia/Tokyo"),
        place(&"x".repeat(1000), "UTC"),
        place("London", "Europe/London"),
    ];
    let list = Places::from_stored(stored.clone(), 4, &TimeZone::UTC);
    assert_eq!(names(&list), ["Tokyo", "London"]);
    assert_eq!(list.home().name, "London");
    let list = Places::from_stored(stored.clone(), 0, &TimeZone::UTC);
    assert_eq!(list.home().name, "Tokyo");
    stored.extend((0..20).map(|i| place(&format!("P{i}"), "UTC")));
    let list = Places::from_stored(stored, usize::MAX, &TimeZone::UTC);
    assert_eq!((list.list().len(), list.home_index()), (MAX_PLACES, 0));
}

#[test]
fn add_stops_at_twelve() {
    let mut list = places(&[("A", "UTC")]);
    for i in 1..12 {
        assert_eq!(list.add(place(&format!("P{i}"), "UTC")), Ok(i));
    }
    assert_eq!(list.add(place("A", "UTC")), Ok(0));
    let error = list.add(place("B", "UTC")).unwrap_err();
    assert_eq!(error.to_string(), "You can keep up to 12 places.");
}

#[test]
fn reorder_remove_and_undo_keep_the_home() {
    let mut list = places(&[("A", "UTC"), ("B", "UTC"), ("C", "UTC")]);
    list.set_home(1);
    assert_eq!(list.move_by(1, -1), 0);
    assert_eq!((names(&list), list.home_index()), (vec!["B", "A", "C"], 0));
    assert_eq!(list.move_by(0, -1), 0);
    assert_eq!(list.move_by(2, 1), 2);
    assert_eq!(list.move_by(9, -1), 9);
    assert_eq!(list.remove(0), None);
    assert_eq!(list.remove(9), None);
    list.set_home(2);
    let removed = list.remove(0).unwrap();
    assert_eq!(
        (names(&list), list.home().name.as_str()),
        (vec!["A", "C"], "C")
    );
    assert_eq!(list.undo(removed), Ok(0));
    assert_eq!(
        (names(&list), list.home().name.as_str()),
        (vec!["B", "A", "C"], "C")
    );
}

#[test]
fn rows_show_date_time_offset_and_difference_to_home() {
    let list = places(&[
        ("New York City", "America/New_York"),
        ("London", "Europe/London"),
        ("Kolkata", "Asia/Kolkata"),
        ("Kathmandu", "Asia/Kathmandu"),
        ("Tokyo", "Asia/Tokyo"),
    ]);
    let view = view(&list, at("2027-03-18T02:00:00Z"), WorkHours::default());
    let times: Vec<_> = view.rows.iter().map(|r| r.time.as_str()).collect();
    assert_eq!(times, ["22:00", "02:00", "07:30", "07:45", "11:00"]);
    let details: Vec<_> = view.rows.iter().map(|r| r.detail.as_str()).collect();
    assert_eq!(
        details[..3],
        [
            "Wed 17 Mar · home",
            "Thu 18 Mar, +1 day · +4 h",
            "Thu 18 Mar, +1 day · +9.5 h"
        ]
    );
    assert_eq!(view.rows[0].offset, "UTC−04:00");
    assert_eq!(view.rows[1].offset, "UTC+00:00");
    assert_eq!(view.rows[3].relation, "+9.75 h");
    assert_eq!((view.selected, view.home_time.as_str()), (22, "22:00"));
}

#[test]
fn the_strip_has_one_cell_per_elapsed_hour() {
    let list = places(&[("New York City", "America/New_York")]);
    for (moment, count) in [
        ("2027-03-14T12:00:00Z", 23),
        ("2027-11-07T12:00:00Z", 25),
        ("2027-06-01T12:00:00Z", 24),
    ] {
        let view = view(&list, at(moment), WorkHours::default());
        assert_eq!(view.cell_starts.len(), count);
        assert_eq!(view.rows[0].cells.len(), count);
    }
    let view = view(&list, at("2027-11-07T12:00:00Z"), WorkHours::default());
    let labels: Vec<_> = view.rows[0].cells[..4].iter().map(|c| &c.label).collect();
    assert_eq!(view.rows[0].cells[0].narrow_label, "Su");
    assert_eq!(labels, ["Sun", "1", "1", "2"]);
}

#[test]
fn groups_break_at_a_new_state_and_at_local_midnight() {
    let list = places(&[("London", "Europe/London"), ("Kolkata", "Asia/Kolkata")]);
    // A Thursday.
    let view = view(&list, at("2027-01-07T12:00:00Z"), WorkHours::default());
    let groups = |row: usize| -> Vec<_> {
        let groups = &view.rows[row].groups;
        groups.iter().map(|g| (g.start, g.len, g.state)).collect()
    };
    use CellState::{Awake, Night, Working};
    assert_eq!(
        groups(0),
        [
            (0, 7, Night),
            (7, 2, Awake),
            (9, 8, Working),
            (17, 5, Awake),
            (22, 2, Night)
        ]
    );
    // 05:30 at the first column; Friday begins at the twentieth.
    assert_eq!(groups(1).last(), Some(&(19, 5, Night)));
    assert_eq!(view.rows[1].cells[0].label, "5");
    assert_eq!(view.rows[1].cells[19].label, "Fri");
    let weekend = super::view(&list, at("2027-01-09T12:00:00Z"), WorkHours::default());
    assert!(!view.rows[0].weekend && view.rows[0].groups.iter().all(|g| !g.weekend));
    assert!(weekend.rows[0].weekend);
}

#[test]
fn a_saturday_keeps_awake_and_night_and_is_never_working() {
    let list = places(&[("London", "Europe/London")]);
    let view = view(&list, at("2027-01-09T12:00:00Z"), WorkHours::default());
    let groups: Vec<_> = view.rows[0]
        .groups
        .iter()
        .map(|g| (g.start, g.len, g.state, g.weekend))
        .collect();
    use CellState::{Awake, Night};
    assert_eq!(
        groups,
        [
            (0, 7, Night, true),
            (7, 15, Awake, true),
            (22, 2, Night, true)
        ]
    );
    assert!(view.working.is_empty());
}

#[test]
fn zones_without_a_midnight_and_across_the_date_line() {
    let list = places(&[
        ("Santiago", "America/Santiago"),
        ("Kiritimati", "Pacific/Kiritimati"),
    ]);
    let view = view(&list, at("2027-09-05T12:00:00Z"), WorkHours::default());
    assert_eq!(view.cell_starts.len(), 23);
    assert!(view.rows[0].cells[0].midnight);
    assert_eq!(view.rows[0].cells[0].label, "Sun");
    assert_eq!(view.rows[1].day_shift, "+1 day");
    assert_eq!(view.rows[1].relation, "+17 h");
}

#[test]
fn the_working_ranges_are_placed_in_columns() {
    let list = places(&[("London", "Europe/London"), ("Kolkata", "Asia/Kolkata")]);
    let view = view(&list, at("2027-01-07T12:00:00Z"), WorkHours::default());
    let range = &view.working[0];
    assert_eq!((range.start, range.end), (9.0, 11.5));
    let same = places(&[("A", "UTC"), ("B", "UTC")]);
    let view = super::view(&same, at("2027-01-07T12:00:00Z"), WorkHours::default());
    assert_eq!(view.rows[1].relation, "same time");
}

#[test]
fn the_years_at_the_limits_do_not_panic() {
    let list = places(&[("K", "Pacific/Kiritimati"), ("H", "Etc/GMT+12")]);
    for moment in [Timestamp::MIN, Timestamp::MAX] {
        for home in 0..2 {
            let mut list = list.clone();
            list.set_home(home);
            let view = view(&list, moment, WorkHours::default());
            assert!(view.selected < view.cell_starts.len().max(1));
            let _ = copy_text(&list, moment);
            for s in [Step::PreviousDay, Step::NextDay, Step::NextHour] {
                let _ = step(moment, s, list.home());
            }
        }
    }
}

#[test]
fn says_when_everyone_is_working() {
    let sentence =
        |list: &[(&str, &str)], work| view(&places(list), at("2027-01-07T12:00:00Z"), work).overlap;
    let hours = WorkHours::default();
    assert_eq!(
        sentence(
            &[("London", "Europe/London"), ("Paris", "Europe/Paris")],
            hours
        ),
        "Everyone is working 09:00 to 16:00 London time"
    );
    assert_eq!(
        sentence(
            &[("London", "Europe/London"), ("Kolkata", "Asia/Kolkata")],
            hours
        ),
        "Everyone is working 09:00 to 11:30 London time"
    );
    assert_eq!(
        sentence(
            &[("London", "Europe/London"), ("Tokyo", "Asia/Tokyo")],
            hours
        ),
        "No overlap in working hours on this day."
    );
    let long = WorkHours::new(0, 24).unwrap();
    assert_eq!(
        sentence(&[("London", "Europe/London")], long),
        "Everyone is working 00:00 to 24:00 London time"
    );
    let split = WorkHours::new(1, 23).unwrap();
    assert_eq!(
        sentence(
            &[("London", "Europe/London"), ("Tokyo", "Asia/Tokyo")],
            split
        ),
        "Everyone is working 01:00 to 14:00 and 16:00 to 23:00 London time"
    );
}

#[test]
fn work_hours_must_be_in_order() {
    for (start, end) in [(9, 9), (17, 9), (-1, 5), (0, 25), (24, 24)] {
        let error = WorkHours::new(start, end).unwrap_err();
        assert_eq!(error.to_string(), "The start must be before the end.");
    }
}

#[test]
fn keys_move_the_moment_on_the_home_clock() {
    let home = place("Kathmandu", "Asia/Kathmandu");
    // 07:52:30 in Kathmandu.
    let moment = at("2027-03-18T02:07:30Z");
    let after = |s| step(moment, s, &home).to_string();
    assert_eq!(after(Step::NextQuarter), "2027-03-18T02:15:00Z");
    assert_eq!(after(Step::PreviousQuarter), "2027-03-18T02:00:00Z");
    assert_eq!(after(Step::NextHour), "2027-03-18T02:15:00Z");
    assert_eq!(after(Step::PreviousHour), "2027-03-18T01:15:00Z");
    assert_eq!(after(Step::NextDay), "2027-03-19T02:07:30Z");
    let aligned = at("2027-03-18T02:15:00Z");
    assert_eq!(
        step(aligned, Step::PreviousQuarter, &home).to_string(),
        "2027-03-18T02:00:00Z"
    );
    // A day earlier keeps the clock time over a clock change.
    let new_york = place("New York City", "America/New_York");
    let before = step(at("2027-03-14T16:00:00Z"), Step::PreviousDay, &new_york);
    assert_eq!(before.to_string(), "2027-03-13T17:00:00Z");
}

#[test]
fn typed_date_and_time_ask_about_a_clock_change() {
    let home = place("New York City", "America/New_York");
    let Ok(Answer::Choose(choice)) = typed_moment("2027-03-14", "02:30", &home, None) else {
        panic!("no question")
    };
    assert!(choice.message.contains("does not exist in New York City"));
    let answer = typed_moment("2027-03-14", "02:30", &home, Some(choice.options[1].pick));
    assert_eq!(answer, Ok(Answer::Ready(at("2027-03-14T07:30:00Z"))));
    for (date, time) in [
        ("2027-3-14", "02:30"),
        ("2027-03-14", "2:30"),
        ("", ""),
        ("é", "1é:00"),
    ] {
        let answer = typed_moment(date, time, &home, None);
        assert_eq!(answer, Err(TimeError::ZoneFields), "{date} {time}");
    }
    assert_eq!(
        typed_moment("2027-02-30", "10:00", &home, None),
        Err(TimeError::NoSuchDateTime)
    );
}

#[test]
fn copies_one_line_per_place() {
    let list = places(&[("Hanoi", "Asia/Bangkok"), ("Honolulu", "Pacific/Honolulu")]);
    assert_eq!(
        copy_text(&list, at("2027-03-14T16:00:00Z")),
        "Hanoi: Sun 2027-03-14 23:00 (UTC+07:00)\r\nHonolulu: Sun 2027-03-14 06:00 (UTC−10:00)"
    );
}

#[test]
fn a_day_step_passes_a_skipped_day() {
    // Samoa had no 2011-12-30.
    let apia = place("Apia", "Pacific/Apia");
    let after = at("2011-12-30T22:00:00Z");
    let before = at("2011-12-29T22:00:00Z");
    assert_eq!(step(after, Step::PreviousDay, &apia), before);
    assert_eq!(step(before, Step::NextDay, &apia), after);
}

#[test]
fn hour_steps_stay_whole_across_a_half_hour_change() {
    let home = place("Lord Howe", "Australia/Lord_Howe");
    for (from, to) in [
        // 01:00 to 03:00 over the gap, and 01:00 to 02:00 over the repeated half hour.
        ("2027-10-02T14:30:00Z", "2027-10-02T16:00:00Z"),
        ("2027-04-03T14:00:00Z", "2027-04-03T15:30:00Z"),
    ] {
        assert_eq!(step(at(from), Step::NextHour, &home), at(to), "{from}");
        assert_eq!(step(at(to), Step::PreviousHour, &home), at(from), "{to}");
    }
}

#[test]
fn gap_buttons_carry_the_date_when_the_dates_differ() {
    let apia = place("Apia", "Pacific/Apia");
    let Ok(Answer::Choose(choice)) = typed_moment("2011-12-30", "12:00", &apia, None) else {
        panic!("no question")
    };
    assert_eq!(
        choice.options.map(|o| o.label),
        [
            "Use 2011-12-29 12:00 (UTC−10:00)",
            "Use 2011-12-31 12:00 (UTC+14:00)"
        ]
    );
}
