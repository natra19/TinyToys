//! What the list shows for one moment: rows, hour cells and the overlap sentence.

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use thiserror::Error;

use tt_core::settings::Place;

use super::places::{Places, time_zone};
use crate::clock;

const HOUR: i64 = 3600;
/// Every current offset is a multiple of this, so working hours start and end on it.
const QUARTER: i64 = 900;
const AWAKE_FROM: i8 = 7;
const AWAKE_UNTIL: i8 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("The start must be before the end.")]
pub struct WorkHoursError;

/// Working hours, `start <= hour < end`, Monday to Friday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkHours {
    start: i8,
    end: i8,
}

impl Default for WorkHours {
    fn default() -> Self {
        Self { start: 9, end: 17 }
    }
}

impl WorkHours {
    /// Start 0 to 23, end 1 to 24, start before end.
    pub fn new(start: i64, end: i64) -> Result<Self, WorkHoursError> {
        if !(0..=23).contains(&start) || !(1..=24).contains(&end) || start >= end {
            return Err(WorkHoursError);
        }
        Ok(Self {
            start: start as i8,
            end: end as i8,
        })
    }

    pub fn start(&self) -> i8 {
        self.start
    }

    pub fn end(&self) -> i8 {
        self.end
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellState {
    Working,
    Awake,
    Night,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// The place's hour at the cell's start, or the weekday (`Thu`) where its date begins.
    pub label: String,
    /// The same with a two-letter weekday (`Th`), for narrow cells.
    pub narrow_label: String,
    /// The place's date begins here (local midnight).
    pub midnight: bool,
}

/// Neighbouring cells of one state and weekend flag; a new group also starts at local midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub start: usize,
    pub len: usize,
    pub state: CellState,
    /// Saturday or Sunday there: marked below the group, never working.
    pub weekend: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub zone: String,
    pub is_home: bool,
    /// The place's current date is a Saturday or Sunday.
    pub weekend: bool,
    /// `HH:MM`.
    pub time: String,
    /// `Thu 18 Mar`.
    pub date: String,
    /// `+1 day`, `−1 day` against home, or empty.
    pub day_shift: String,
    /// `home`, `same time`, or the hours against home such as `+5.5 h`.
    pub relation: String,
    /// The second line: `Wed 17 Mar, −1 day · −11 h`.
    pub detail: String,
    /// `UTC+07:00`.
    pub offset: String,
    pub cells: Vec<Cell>,
    pub groups: Vec<Group>,
}

/// A stretch of the home day in which every place is working.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkRange {
    /// In columns from the left edge of the grid.
    pub start: f32,
    pub end: f32,
    /// Home clock times; the end of the day is `24:00`.
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    /// Start of each column: what a click or drag selects. 23 to 25 of them.
    pub cell_starts: Vec<Timestamp>,
    /// The column of the moment.
    pub selected: usize,
    /// Home time shown above the column.
    pub home_time: String,
    pub working: Vec<WorkRange>,
    /// The sentence built from `working`.
    pub overlap: String,
}

/// The first instant of the date `days` after the moment's date in `tz`.
fn day_start(moment: &ZonedDateTime, days: i64) -> Timestamp {
    let limit = if days > 0 {
        Timestamp::MAX
    } else {
        Timestamp::MIN
    };
    moment
        .date()
        .checked_add(SignedDuration::from_hours(24 * days))
        // A skipped midnight gives the first instant after the gap, a repeated one the first.
        .and_then(|date| date.to_zoned_datetime(moment.time_zone().clone()))
        .map_or(limit, |zoned| zoned.timestamp())
}

fn is_weekend(local: &ZonedDateTime) -> bool {
    local.weekday().to_monday_zero_offset() >= 5
}

fn cell_state(local: &ZonedDateTime, work: WorkHours) -> CellState {
    let hour = local.hour();
    if !is_weekend(local) && (work.start..work.end).contains(&hour) {
        CellState::Working
    } else if (AWAKE_FROM..AWAKE_UNTIL).contains(&hour) {
        CellState::Awake
    } else {
        CellState::Night
    }
}

fn strip(tz: &TimeZone, starts: &[Timestamp], work: WorkHours) -> (Vec<Cell>, Vec<Group>) {
    // The date an hour before the grid, so that a skipped midnight still begins the day.
    let mut previous = starts
        .first()
        .and_then(|first| first.checked_sub(SignedDuration::from_hours(1)).ok())
        .map(|before| before.to_zoned_datetime(tz.clone()).date());
    let mut cells = Vec::with_capacity(starts.len());
    let mut groups: Vec<Group> = Vec::new();
    for (index, start) in starts.iter().enumerate() {
        let local = start.to_zoned_datetime(tz.clone());
        let date = local.date();
        // Not only hour 0: some zones skip midnight, and a repeated one begins the day once.
        let midnight = previous.is_some_and(|d| d < date);
        previous = Some(date);
        let (label, narrow_label) = if midnight {
            let day = clock::short_weekday(local.weekday());
            (day.to_owned(), day[..2].to_owned())
        } else {
            (local.hour().to_string(), local.hour().to_string())
        };
        cells.push(Cell {
            label,
            narrow_label,
            midnight,
        });
        let state = cell_state(&local, work);
        let weekend = is_weekend(&local);
        match groups.last_mut() {
            Some(group) if (group.state, group.weekend) == (state, weekend) && !midnight => {
                group.len += 1;
            }
            _ => groups.push(Group {
                start: index,
                len: 1,
                state,
                weekend,
            }),
        }
    }
    (cells, groups)
}

/// `+5.5 h`, `−12 h`.
fn ahead(seconds: i32) -> String {
    let sign = if seconds < 0 { '−' } else { '+' };
    let hours = format!("{:.2}", f64::from(seconds.unsigned_abs()) / HOUR as f64);
    let hours = hours.trim_end_matches('0').trim_end_matches('.');
    format!("{sign}{hours} h")
}

fn day_shift(local: &ZonedDateTime, home: &ZonedDateTime) -> String {
    let days = home
        .date()
        .until((jiff::Unit::Day, local.date()))
        .map_or(0, |span| span.get_days());
    let plural = if days.abs() == 1 { "" } else { "s" };
    match days {
        0 => String::new(),
        1.. => format!("+{days} day{plural}"),
        _ => format!("−{} day{plural}", days.unsigned_abs()),
    }
}

fn row(
    place: &Place,
    is_home: bool,
    home: &ZonedDateTime,
    starts: &[Timestamp],
    work: WorkHours,
) -> Row {
    let tz = time_zone(place);
    let local = home.timestamp().to_zoned_datetime(tz.clone());
    let date = format!(
        "{} {} {}",
        clock::short_weekday(local.weekday()),
        local.day(),
        clock::short_month(local.month())
    );
    let seconds = local.offset().seconds() - home.offset().seconds();
    let relation = if is_home {
        "home".to_owned()
    } else if seconds == 0 {
        "same time".to_owned()
    } else {
        ahead(seconds)
    };
    let day_shift = day_shift(&local, home);
    let detail = if day_shift.is_empty() {
        format!("{date} · {relation}")
    } else {
        format!("{date}, {day_shift} · {relation}")
    };
    let (cells, groups) = strip(&tz, starts, work);
    Row {
        name: place.name.clone(),
        zone: place.zone.clone(),
        is_home,
        weekend: is_weekend(&local),
        time: clock::hour_minute(local.datetime()),
        date,
        day_shift,
        relation,
        detail,
        offset: clock::utc_offset(local.offset()),
        cells,
        groups,
    }
}

/// Sampled each quarter hour: cell starts would be wrong for half-hour zones.
fn working(places: &Places, day: (Timestamp, Timestamp), work: WorkHours) -> Vec<WorkRange> {
    let zones: Vec<TimeZone> = places.list().iter().map(time_zone).collect();
    let home = time_zone(places.home());
    let (start, end) = (day.0.as_second(), day.1.as_second());
    let instant_of = |second: i64| Timestamp::from_second(second).unwrap_or(day.0);
    let clock_of = |second: i64| {
        if second >= end {
            return "24:00".to_owned();
        }
        clock::hour_minute(
            instant_of(second)
                .to_zoned_datetime(home.clone())
                .datetime(),
        )
    };
    let column = |second: i64| (second - start) as f32 / HOUR as f32;
    let all_working = |second: i64| {
        let instant = instant_of(second);
        zones.iter().all(|tz| {
            cell_state(&instant.to_zoned_datetime(tz.clone()), work) == CellState::Working
        })
    };
    let mut ranges = Vec::new();
    let mut open = None;
    let mut second = start;
    while second <= end {
        let all = second < end && all_working(second);
        match (all, open) {
            (true, None) => open = Some(second),
            (false, Some(from)) => {
                let to = second.min(end);
                ranges.push(WorkRange {
                    start: column(from),
                    end: column(to),
                    from: clock_of(from),
                    to: clock_of(to),
                });
                open = None;
            }
            _ => {}
        }
        second += QUARTER;
    }
    ranges
}

fn sentence(ranges: &[WorkRange], home: &str) -> String {
    if ranges.is_empty() {
        return "No overlap in working hours on this day.".to_owned();
    }
    let ranges: Vec<String> = ranges
        .iter()
        .map(|r| format!("{} to {}", r.from, r.to))
        .collect();
    format!("Everyone is working {} {home} time", ranges.join(" and "))
}

/// Everything the Time zones tab shows for `moment`. Cells cover the home place's current day.
pub fn view(places: &Places, moment: Timestamp, work: WorkHours) -> View {
    let home = moment.to_zoned_datetime(time_zone(places.home()));
    let (start, end) = (day_start(&home, 0), day_start(&home, 1));
    let count = (end.as_second() - start.as_second() + HOUR - 1) / HOUR;
    let cell_starts: Vec<Timestamp> = (0..count.max(1))
        .filter_map(|i| Timestamp::from_second(start.as_second() + i * HOUR).ok())
        .collect();
    let elapsed = (moment.as_second() - start.as_second()).max(0) / HOUR;
    let rows = places
        .list()
        .iter()
        .enumerate()
        .map(|(i, place)| row(place, i == places.home_index(), &home, &cell_starts, work))
        .collect();
    let working = working(places, (start, end), work);
    View {
        rows,
        selected: (elapsed as usize).min(cell_starts.len().saturating_sub(1)),
        home_time: clock::hour_minute(home.datetime()),
        overlap: sentence(&working, &places.home().name),
        working,
        cell_starts,
    }
}
