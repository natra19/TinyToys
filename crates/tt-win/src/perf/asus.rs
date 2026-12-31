//! Read-only values of the preinstalled ASUS driver.

use tt_core::perf::{Reading, Unavailable};

use super::ioctl;
use crate::handle::{OwnedHandle, wide};

const CONTROL_CODE: u32 = 0x0022_240C;
/// `DSTS`, the read method. The set method and init are never sent.
const DSTS: u32 = 0x5354_5344;
const PRESENT: u32 = 0x0001_0000;

/// The only values this module can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sensor {
    CpuFan,
    GpuFan,
    CpuTemperature,
}

impl Sensor {
    fn id(self) -> u32 {
        match self {
            Self::CpuFan => 0x0011_0013,
            Self::GpuFan => 0x0011_0014,
            Self::CpuTemperature => 0x0012_0094,
        }
    }

    fn request(self) -> [u8; 16] {
        let mut request = [0u8; 16];
        let words = [DSTS, 8, self.id(), 0].map(u32::to_le_bytes);
        request.copy_from_slice(words.as_flattened());
        request
    }

    /// Degrees Celsius or rpm from the driver's first output word.
    fn decode(self, word: u32) -> Reading<u32> {
        if word & PRESENT == 0 {
            return Err(Unavailable::NotReported);
        }
        let value = word & 0xFFFF;
        let (value, plausible) = match self {
            Self::CpuTemperature => (value, (1..=125).contains(&value)),
            Self::CpuFan | Self::GpuFan => (value * 100, value <= 100),
        };
        plausible.then_some(value).ok_or(Unavailable::NotReported)
    }
}

/// CPU and GPU fan in rpm; `None` on a PC without the driver.
pub(crate) fn fans() -> Option<(Reading<u32>, Reading<u32>)> {
    let asus = Asus::open()?;
    Some((asus.read(Sensor::CpuFan), asus.read(Sensor::GpuFan)))
}

/// The open driver device.
pub(super) struct Asus(OwnedHandle);

impl Asus {
    /// `None` on a PC without the driver.
    pub(super) fn open() -> Option<Self> {
        // The control code needs no access rights.
        ioctl::open(&wide(r"\\.\ATKACPI"), 0).ok().map(Self)
    }

    pub(super) fn read(&self, sensor: Sensor) -> Reading<u32> {
        let mut output = [0u8; 16];
        let written = ioctl::control(&self.0, CONTROL_CODE, &sensor.request(), &mut output)
            .map_err(|_| Unavailable::Failed)?;
        let word = ioctl::u32_at(&output[..written], 0).ok_or(Unavailable::NotReported)?;
        sensor.decode(word)
    }
}

#[cfg(test)]
mod tests;
