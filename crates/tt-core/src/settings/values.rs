//! Value types of the settings, and range checks.

use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteColor {
    #[default]
    Straw,
    Clay,
    Sage,
    Mist,
    Lilac,
    Paper,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AfterPick {
    #[default]
    Copy,
    Details,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AwakeMode {
    #[default]
    Indefinite,
    Duration,
    Until,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("expected \"tool\", \"accent\" or \"#RRGGBB\"")]
    BorderColor,
    #[error("expected a 24-hour time as \"HH:MM\"")]
    TimeOfDay,
}

/// Colour of the Always On Top border.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderColor {
    /// The tool's mid tone.
    #[default]
    Tool,
    /// The Windows accent colour.
    Accent,
    Rgb {
        red: u8,
        green: u8,
        blue: u8,
    },
}

impl fmt::Display for BorderColor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tool => formatter.write_str("tool"),
            Self::Accent => formatter.write_str("accent"),
            Self::Rgb { red, green, blue } => write!(formatter, "#{red:02X}{green:02X}{blue:02X}"),
        }
    }
}

impl FromStr for BorderColor {
    type Err = ValueError;

    fn from_str(text: &str) -> Result<Self, ValueError> {
        match text {
            "tool" => return Ok(Self::Tool),
            "accent" => return Ok(Self::Accent),
            _ => {}
        }
        let digits = text
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or(ValueError::BorderColor)?;
        let value = u32::from_str_radix(digits, 16).map_err(|_| ValueError::BorderColor)?;
        let [_, red, green, blue] = value.to_be_bytes();
        Ok(Self::Rgb { red, green, blue })
    }
}

/// A local time of day, `"HH:MM"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeOfDay {
    hour: u8,
    minute: u8,
}

impl TimeOfDay {
    pub fn new(hour: u8, minute: u8) -> Result<Self, ValueError> {
        if hour > 23 || minute > 59 {
            return Err(ValueError::TimeOfDay);
        }
        Ok(Self { hour, minute })
    }

    pub fn hour(self) -> u8 {
        self.hour
    }

    pub fn minute(self) -> u8 {
        self.minute
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl FromStr for TimeOfDay {
    type Err = ValueError;

    fn from_str(text: &str) -> Result<Self, ValueError> {
        let two_digits = |part: &str| {
            (part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
                .ok_or(ValueError::TimeOfDay)
        };
        let (hour, minute) = text.split_once(':').ok_or(ValueError::TimeOfDay)?;
        Self::new(two_digits(hour)?, two_digits(minute)?)
    }
}

/// Serde through `Display` and `FromStr`.
macro_rules! serde_as_text {
    ($type:ty) => {
        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(D::Error::custom)
            }
        }
    };
}

serde_as_text!(BorderColor);
serde_as_text!(TimeOfDay);

/// Deserializes an integer and refuses it outside `range`.
pub(super) fn ranged<'de, D, T>(deserializer: D, range: RangeInclusive<T>) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + PartialOrd,
{
    let value = T::deserialize(deserializer)?;
    if !range.contains(&value) {
        return Err(D::Error::custom("out of range"));
    }
    Ok(value)
}
