//! Process facts by identity, read a few at a time so that the first list appears at once.

use std::collections::HashMap;
use std::sync::Arc;

use tt_core::perf::{ProcessFacts, ProcessIdentity, ProcessRecord};

/// Processes read per tick.
const BUDGET: usize = 100;
/// Ticks before a process that could not be read is tried again.
const RETRY_AFTER: u64 = 30;

struct Entry {
    /// `None` when the read failed altogether.
    facts: Option<Arc<ProcessFacts>>,
    /// The tick to read it again, for one that was not fully readable.
    again: Option<u64>,
}

#[derive(Default)]
pub(super) struct FactsCache {
    entries: HashMap<ProcessIdentity, Entry>,
    tick: u64,
}

impl FactsCache {
    /// Reads up to the budget, new processes with a window first, and forgets processes that
    /// are gone. `read` returns `None` for a process that exited.
    pub(super) fn update<E>(
        &mut self,
        processes: &[ProcessRecord],
        mut read: impl FnMut(ProcessIdentity) -> Option<Result<ProcessFacts, E>>,
    ) -> HashMap<ProcessIdentity, Arc<ProcessFacts>> {
        self.tick += 1;
        let tick = self.tick;
        let mut listed = HashMap::with_capacity(processes.len());
        for record in processes {
            if let Some(entry) = self.entries.remove(&record.identity) {
                listed.insert(record.identity, entry);
            }
        }
        self.entries = listed;

        let mut wanted: Vec<(u8, ProcessIdentity)> = processes
            .iter()
            .filter_map(|record| {
                let rank = match self.entries.get(&record.identity) {
                    None if record.has_window => 0,
                    None => 1,
                    Some(entry) if entry.again.is_some_and(|again| again <= tick) => 2,
                    Some(_) => return None,
                };
                Some((rank, record.identity))
            })
            .collect();
        wanted.sort_by_key(|(rank, _)| *rank);
        for (_, identity) in wanted.into_iter().take(BUDGET) {
            let Some(result) = read(identity) else {
                continue;
            };
            let facts = result.ok().map(Arc::new);
            let readable = facts
                .as_ref()
                .is_some_and(|facts| facts.path.is_ok() && facts.access.is_ok());
            let again = (!readable).then_some(tick + RETRY_AFTER);
            self.entries.insert(identity, Entry { facts, again });
        }

        self.entries
            .iter()
            .filter_map(|(identity, entry)| Some((*identity, entry.facts.clone()?)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
