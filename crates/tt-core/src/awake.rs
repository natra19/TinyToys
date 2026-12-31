//! Awake: the modes, when they end and how that is worded. Both clocks and the time zone are
//! passed in.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::convert::LocalTime;
use crate::settings::TimeOfDay;

const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Follow the power plan.
    Off,
    Indefinite,
    For {
        minutes: u16,
    },
    /// The next occurrence of a local time.
    Until {
        time: TimeOfDay,
    },
}

/// The instant a mode ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Milliseconds since the system started, sleep included: clock changes have no effect.
    Boot(u64),
    /// An instant of the wall clock.
    Wall(SystemTime),
}

/// The clocks at one moment.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    /// Milliseconds since the system started, sleep included.
    pub boot_ms: u64,
    pub utc: SystemTime,
    /// An instant in the current time zone.
    pub local: &'a dyn Fn(SystemTime) -> Option<LocalTime>,
}

/// A started mode. The end never moves once the mode has started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mode: Mode,
    pub end: Option<End>,
}

impl Plan {
    pub const OFF: Self = Self {
        mode: Mode::Off,
        end: None,
    };

    /// `None` when the time zone cannot say when a time of day is.
    pub fn start(mode: Mode, now: Now<'_>) -> Option<Self> {
        let end = match mode {
            Mode::Off | Mode::Indefinite => None,
            Mode::For { minutes } => Some(End::Boot(
                now.boot_ms.saturating_add(u64::from(minutes) * 60_000),
            )),
            Mode::Until { time } => Some(End::Wall(next_occurrence(time, now)?)),
        };
        Some(Self { mode, end })
    }

    /// Time left; `None` for a mode without an end.
    pub fn remaining(&self, now: Now<'_>) -> Option<Duration> {
        self.end.map(|end| match end {
            End::Boot(at) => Duration::from_millis(at.saturating_sub(now.boot_ms)),
            End::Wall(at) => at.duration_since(now.utc).unwrap_or_default(),
        })
    }

    pub fn expired(&self, now: Now<'_>) -> bool {
        self.remaining(now).is_some_and(|left| left.is_zero())
    }

    /// The line for the Overview.
    pub fn status(&self, now: Now<'_>) -> String {
        match (self.mode, self.remaining(now)) {
            (Mode::Off, _) => "Off".to_owned(),
            (Mode::For { .. }, Some(left)) => format!("Keeping awake, {} left", minutes(left)),
            (Mode::Until { .. }, _) => self.ends_at(now),
            _ => "Keeping awake".to_owned(),
        }
    }

    /// The line of the settings page, which counts down the seconds.
    pub fn countdown(&self, now: Now<'_>) -> String {
        match (self.mode, self.remaining(now)) {
            (Mode::Off, _) => "Off".to_owned(),
            (Mode::For { .. }, Some(left)) => format!("Keeping awake, {} left", clock(left)),
            (Mode::Until { .. }, Some(left)) => {
                format!("{}, {} left", self.ends_at(now), clock(left))
            }
            _ => "Keeping awake".to_owned(),
        }
    }

    /// The tray tooltip, which needs no ticking; `None` while off.
    pub fn tooltip(&self, now: Now<'_>) -> Option<String> {
        (self.mode != Mode::Off).then(|| self.ends_at(now))
    }

    /// "Keeping awake until HH:MM", or without the time for a mode without an end.
    fn ends_at(&self, now: Now<'_>) -> String {
        let end = self.end.and_then(|end| match end {
            End::Wall(at) => Some(at),
            End::Boot(_) => now.utc.checked_add(self.remaining(now)?),
        });
        match end.and_then(|at| (now.local)(at)) {
            Some(at) => format!("Keeping awake until {:02}:{:02}", at.hour, at.minute),
            None => "Keeping awake".to_owned(),
        }
    }
}

/// Whole minutes, rounded up: never "0 min" while there is time left.
fn minutes(left: Duration) -> String {
    let minutes = left.as_millis().div_ceil(60_000).max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// `m:ss` or `h:mm:ss`, rounded up.
fn clock(left: Duration) -> String {
    let seconds = left.as_millis().div_ceil(1000).max(1);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// The first instant after now at which the local clock shows `time`. A time that a change to
/// summer time skips moves forward by the gap.
fn next_occurrence(time: TimeOfDay, now: Now<'_>) -> Option<SystemTime> {
    let today = civil_seconds((now.local)(now.utc)?).div_euclid(DAY) * DAY;
    let of_day = i64::from(time.hour()) * 3600 + i64::from(time.minute()) * 60;
    for day in 0..3 {
        let [first, second] = instants(today + day * DAY + of_day, now.local)?;
        for instant in [first, second] {
            if instant > now.utc {
                return Some(instant);
            }
        }
    }
    None
}

/// The instants at which the local clock shows `wall`, earliest first: twice the same one
/// unless the clock is set back over it.
fn instants(wall: i64, local: &dyn Fn(SystemTime) -> Option<LocalTime>) -> Option<[SystemTime; 2]> {
    // the offset a day before and a day after: any change of it lies between
    let offset = |probe: i64| Some(civil_seconds(local(instant(probe)?)?) - probe);
    let (before, after) = (offset(wall - DAY)?, offset(wall + DAY)?);
    let shown = |utc: i64| Some(civil_seconds(local(instant(utc)?)?) == wall);
    let (early, late) = (wall - before.max(after), wall - before.min(after));
    let chosen = match (shown(early)?, shown(late)?) {
        (true, true) => [early, late],
        (true, false) => [early, early],
        (false, true) => [late, late],
        (false, false) => [wall - before, wall - before],
    };
    Some([instant(chosen[0])?, instant(chosen[1])?])
}

fn instant(seconds: i64) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(seconds).ok()?))
}

/// Seconds from 1970-01-01 00:00 on the same clock as `time`.
fn civil_seconds(time: LocalTime) -> i64 {
    // days from civil, with the year starting in March so that the leap day comes last
    let month = i64::from(time.month);
    let year = i64::from(time.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(time.day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * DAY + i64::from(time.hour) * 3600 + i64::from(time.minute) * 60 + i64::from(time.second)
}

#[cfg(test)]
mod tests;
