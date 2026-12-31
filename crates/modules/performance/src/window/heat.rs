//! The heat step of a number in the process list, from its raw value.

use tt_core::perf::Reading;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Cpu,
    /// Bytes.
    Memory,
    /// Bytes per second.
    Io,
    Gpu,
}

const KIB: f64 = 1024.0;
const MIB: f64 = 1024.0 * KIB;
const GIB: f64 = 1024.0 * MIB;

impl Column {
    /// Where the steps 1 to 4 begin.
    fn steps(self) -> [f64; 4] {
        match self {
            Self::Cpu => [1.0, 5.0, 15.0, 40.0],
            Self::Memory => [100.0 * MIB, 500.0 * MIB, 1.5 * GIB, 4.0 * GIB],
            Self::Io => [100.0 * KIB, MIB, 10.0 * MIB, 50.0 * MIB],
            Self::Gpu => [1.0, 10.0, 30.0, 70.0],
        }
    }
}

/// 0 (no tint) to 4. A value that cannot be read has none.
pub(crate) fn heat(column: Column, value: Reading<f64>) -> i32 {
    value.map_or(0, |value| {
        column.steps().iter().filter(|&&from| value >= from).count() as i32
    })
}

#[cfg(test)]
mod tests;
