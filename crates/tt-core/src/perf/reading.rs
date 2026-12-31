//! A value that may be missing, with the reason. A missing value is never 0.

/// Why a value could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unavailable {
    /// The process is elevated, another user's or protected.
    Protected,
    /// What is known about the process has not been read yet.
    NotRead,
    /// Windows or the driver gives no value.
    NotReported,
    /// A rate needs two samples.
    NotMeasuredYet,
    NoPowerMeter,
    NoGpuTemperature,
    NoDiskTemperature,
    /// The user has not turned the firmware thermal zones on.
    ThermalZonesOff,
    /// The disk's controller has a vendor's driver, and the user has not allowed asking it.
    DiskDriver,
    /// The driver of the disk's controller cannot be found out, so it is not asked.
    DiskDriverUnknown,
    /// The GPU is on but unused, and is not queried so that it can go to sleep.
    Idle,
    /// The GPU is not in D0 and is not queried.
    Asleep,
    /// The source failed; it is retried when the tab is opened again.
    Failed,
}

/// A value, or why there is none.
pub type Reading<T> = Result<T, Unavailable>;

impl Unavailable {
    /// The reason as one sentence.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Protected => "Windows protects this process.",
            Self::NotRead => "This process has not been read yet.",
            Self::NotReported => "Windows does not report it.",
            Self::NotMeasuredYet => "It is measured from the next update.",
            Self::NoPowerMeter => "This PC has no power meter for the processor.",
            Self::NoGpuTemperature => "This GPU does not report temperature.",
            Self::NoDiskTemperature => "This disk does not report temperature.",
            Self::ThermalZonesOff => "Firmware thermal zones are turned off in Settings.",
            Self::DiskDriver => {
                "This disk's storage driver is not from Microsoft. Turn it on in Settings to ask it."
            }
            Self::DiskDriverUnknown => {
                "This disk's storage driver could not be identified, so it is not asked."
            }
            Self::Idle => "The GPU is idle and is left alone so that it can sleep.",
            Self::Asleep => "the GPU is asleep and is not woken to read it.",
            Self::Failed => "Couldn't read it from Windows.",
        }
    }

    /// `Not available` followed by the reason, as tiles and details show it.
    pub fn message(self) -> String {
        match self {
            Self::Asleep => self.hint(),
            _ => format!("Not available. {}", self.reason()),
        }
    }

    /// The tooltip and accessible description of a `—` cell.
    pub fn hint(self) -> String {
        format!("Not available: {}", self.reason())
    }
}
