//! Parsing and adding up the GPU counter instances.
//!
//! Engines are named `pid_N_luid_H_L_phys_P_eng_E_engtype_T`, adapter memory
//! `luid_H_L_phys_P`.

use std::collections::{HashMap, HashSet};

use tt_core::perf::GpuEngines;

use crate::perf::pdh::Items;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Engine<'a> {
    pid: u32,
    luid: u64,
    phys: u32,
    eng: u32,
    kind: &'a str,
}

/// The LUID at the start of `0xH_0xL...`, and what follows it.
fn luid(text: &str) -> Option<(u64, &str)> {
    let hex = |part: &str| u32::from_str_radix(part.strip_prefix("0x")?, 16).ok();
    let mut parts = text.splitn(3, '_');
    let high = hex(parts.next()?)?;
    let low = hex(parts.next()?)?;
    let luid = u64::from(high) << 32 | u64::from(low);
    Some((luid, parts.next().unwrap_or("")))
}

fn engine(name: &str) -> Option<Engine<'_>> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once("_luid_")?;
    let (luid, rest) = luid(rest)?;
    let (phys, rest) = rest.strip_prefix("phys_")?.split_once("_eng_")?;
    let (eng, kind) = rest.split_once("_engtype_")?;
    Some(Engine {
        pid: pid.parse().ok()?,
        luid,
        phys: phys.parse().ok()?,
        eng: eng.parse().ok()?,
        kind: if kind.is_empty() { "Other" } else { kind },
    })
}

fn valid(items: &Items) -> impl Iterator<Item = (Engine<'_>, f64)> {
    items
        .iter()
        .filter_map(|(name, value)| Some((engine(name)?, (*value)?)))
}

/// Per process and engine type the sum of its counters, percent. Idle ones are left out.
pub(super) fn per_process(items: &Items) -> HashMap<u32, GpuEngines> {
    let mut out: HashMap<u32, GpuEngines> = HashMap::new();
    for (engine, value) in valid(items).filter(|&(_, v)| v > 0.0) {
        let sum = out
            .entry(engine.pid)
            .or_default()
            .entry(engine.kind.to_owned())
            .or_default();
        *sum = (*sum + value as f32).min(100.0);
    }
    out
}

/// The busiest engine of an adapter, each engine summed over processes; `None` if the
/// adapter has no valid counter.
pub(super) fn busiest(items: &Items, adapter: u64) -> Option<f64> {
    let mut sums: HashMap<(u32, u32), f64> = HashMap::new();
    for (engine, value) in valid(items).filter(|(e, _)| e.luid == adapter) {
        *sums.entry((engine.phys, engine.eng)).or_default() += value;
    }
    sums.into_values().reduce(f64::max).map(|v| v.min(100.0))
}

/// The adapters on which some process has engine load.
pub(super) fn loaded(items: &Items) -> HashSet<u64> {
    valid(items)
        .filter(|&(_, v)| v > 0.0)
        .map(|(e, _)| e.luid)
        .collect()
}

/// Dedicated bytes in use on an adapter.
pub(super) fn memory(items: &Items, adapter: u64) -> Option<f64> {
    items
        .iter()
        .filter(|(name, _)| {
            let found = name.strip_prefix("luid_").and_then(luid);
            found.is_some_and(|(l, _)| l == adapter)
        })
        .filter_map(|&(_, value)| value)
        .reduce(|a, b| a + b)
}

#[cfg(test)]
mod tests;
