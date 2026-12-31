//! Records for the tests of the history core.

use super::{ProcessUse, Record, Totals};

/// 2026-12-29 00:00:00 UTC.
pub(crate) const DAY_START_MS: i64 = 1_798_502_400_000;
pub(crate) const DAY_MS: i64 = 86_400_000;

pub(crate) fn process(name: &str, cpu: f32, memory_mb: u32) -> ProcessUse {
    ProcessUse {
        name: name.into(),
        cpu_percent: Some(cpu),
        memory_mb: Some(memory_mb),
        count: 1,
    }
}

pub(crate) fn record(time_ms: i64, cpu: f32) -> Record {
    Record {
        time_ms,
        totals: Totals {
            cpu_percent: Some(cpu),
            memory_used_mb: Some(8_000),
            memory_total_mb: Some(16_000),
            ..Totals::default()
        },
        processes: vec![process("tool.exe", cpu, 100)],
    }
}
