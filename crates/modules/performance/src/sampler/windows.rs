//! The real [`Source`]: `tt-win`'s device sources and process snapshot.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use tt_core::perf::{Demand, PerfSample, ProcessList, ProcessRecord, Reading, Unavailable};
use tt_win::net_tables;
use tt_win::perf::Sources;
use tt_win::process::{ProcessError, Snapshot, facts};

use super::facts::FactsCache;
use super::{MakeSource, Source};

#[derive(Default)]
pub(crate) struct Windows {
    sources: Sources,
    snapshot: Snapshot,
    facts: FactsCache,
}

impl Source for Windows {
    fn sample(&mut self, demand: &Demand) -> PerfSample {
        let at = Instant::now();
        let processes = if demand.processes {
            Some(self.processes())
        } else {
            demand.wants_process_list().then(|| self.plain_processes())
        };
        PerfSample {
            at,
            processes,
            totals: demand.processes.then(|| self.sources.sample_totals()),
            devices: self.sources.sample_devices(demand),
            connections: demand.connections.then(net_tables::endpoints),
        }
    }

    fn release(&mut self, demand: &Demand) {
        self.sources.release(demand);
    }

    fn retry(&mut self) {
        self.sources.retry();
    }
}

impl Windows {
    /// The sources are made on the thread that uses them.
    pub(crate) fn make() -> MakeSource {
        Arc::new(|| Box::new(Self::default()))
    }

    /// No process is opened, no window looked at and no GPU counter read.
    fn plain_processes(&mut self) -> Reading<ProcessList> {
        let processes = self.snapshot.take_plain().map_err(unreadable)?;
        Ok(ProcessList {
            processes,
            facts: HashMap::new(),
            gpu: Err(Unavailable::NotReported),
            logical_processors: logical_processors(),
        })
    }

    fn processes(&mut self) -> Reading<ProcessList> {
        let processes: Vec<ProcessRecord> = self.snapshot.take().map_err(unreadable)?;
        let facts = self
            .facts
            .update(&processes, |identity| match facts(identity) {
                Ok(facts) => Some(Ok(facts)),
                // gone between the snapshot and now
                Err(ProcessError::Gone) => None,
                Err(error) => Some(Err(error)),
            });
        Ok(ProcessList {
            facts,
            gpu: self.sources.sample_gpu_processes(),
            logical_processors: logical_processors(),
            processes,
        })
    }
}

fn unreadable(error: ProcessError) -> Unavailable {
    tracing::warn!(%error, "no process snapshot");
    Unavailable::Failed
}

fn logical_processors() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}
