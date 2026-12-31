//! Which logical processors are P-cores and which are E-cores. Read once by the caller.

use tt_core::perf::{CoreClass, CoreClasses, LogicalProcessor};

use crate::system_info::{AFFINITY, GROUP_COUNT, MASKS, core_records};

/// `EfficiencyClass` of a core record: after the relationship, the size and the flags.
const EFFICIENCY_CLASS: usize = 9;

/// `None` when every core has the same class, or when Windows cannot say.
pub fn core_classes() -> Option<CoreClasses> {
    classes(&core_records().ok()?)
}

/// From `RelationProcessorCore` records; `None` also if a record is cut or malformed.
fn classes(mut records: &[u8]) -> Option<CoreClasses> {
    // (efficiency class, logical processors) of each core
    let mut cores: Vec<(u8, Vec<(u16, u8)>)> = Vec::new();
    while !records.is_empty() {
        let size = u32::from_le_bytes(records.get(4..8)?.try_into().ok()?) as usize;
        let record = records.get(..size).filter(|r| r.len() >= MASKS)?;
        let groups = u16::from_le_bytes(record.get(GROUP_COUNT..MASKS)?.try_into().ok()?);
        let mut processors = Vec::new();
        for index in 0..usize::from(groups) {
            let at = MASKS + index * AFFINITY;
            let affinity = record.get(at..at + size_of::<usize>() + 2)?;
            let (mask, group) = affinity.split_at(size_of::<usize>());
            let mask = usize::from_le_bytes(mask.try_into().ok()?);
            let group = u16::from_le_bytes(group.try_into().ok()?);
            let set = (0..usize::BITS as u8).filter(|&bit| mask & (1 << bit) != 0);
            processors.extend(set.map(|number| (group, number)));
        }
        cores.push((record[EFFICIENCY_CLASS], processors));
        records = &records[size..];
    }
    let highest = cores.iter().map(|core| core.0).max()?;
    if cores.iter().all(|core| core.0 == highest) {
        return None;
    }
    let performance_cores = cores.iter().filter(|core| core.0 == highest).count() as u32;
    let efficiency_cores = cores.len() as u32 - performance_cores;
    let mut processors: Vec<LogicalProcessor> = cores
        .into_iter()
        .flat_map(|(class, processors)| {
            let class = if class == highest {
                CoreClass::Performance
            } else {
                CoreClass::Efficiency
            };
            processors
                .into_iter()
                .map(move |(group, number)| LogicalProcessor {
                    group,
                    number,
                    class,
                })
        })
        .collect();
    processors.sort_by_key(|at| (at.group, at.number));
    Some(CoreClasses {
        processors,
        performance_cores,
        efficiency_cores,
    })
}

#[cfg(test)]
mod tests;
