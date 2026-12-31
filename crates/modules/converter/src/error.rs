//! Every message of the spec's error table that belongs to Time and Time zones.

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimeError {
    #[error("Couldn't read this. Try 1798761600, 2027-01-01 09:30 or 2027-01-01T09:30:00Z.")]
    Unreadable,
    #[error("Too many digits for a Unix time.")]
    TooManyDigits,
    #[error("Only seconds can have a fraction.")]
    FractionNotAllowed,
    #[error("Out of range. Dates from year -9999 to 9999 are supported.")]
    OutOfRange,
    #[error("This date or time does not exist.")]
    NoSuchDateTime,
    #[error("Unknown time zone “{0}”.")]
    UnknownZone(String),
    #[error("The offset does not match {0} at that time.")]
    OffsetMismatch(String),
    #[error("Couldn't read this duration. Try 90m, 1h30m, 2d 4h or PT1H30M.")]
    Duration,
    #[error("Years and months have no fixed length. Use Add or subtract.")]
    CalendarDuration,
    /// A duration too large to compute with.
    #[error("Out of range.")]
    DurationRange,
    #[error("Couldn't read this. Try 1y 2mo 3d or 4h 30m.")]
    Amount,
    #[error("Enter a date, for example 2027-01-31 or 2027-01-31 18:00.")]
    DateField,
    #[error("Enter a date as YYYY-MM-DD and a time as HH:MM.")]
    ZoneFields,
}
