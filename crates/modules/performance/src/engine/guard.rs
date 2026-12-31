//! The checks made on fresh data before a process is ended or changed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tt_core::perf::{ProcessIdentity, ProcessList, ProcessRecord};
use tt_win::process::{
    ProcessError, Rights, Snapshot, Target, facts, own_image_path, windows_directory,
};

use super::Blocked;
use crate::list::display_name;
use crate::rules::{self, Refusal};

/// TinyToys itself: this process, and any other run from the same executable file. Both paths
/// are as `QueryFullProcessImageNameW` gives them.
fn is_own(pid: u32, path: Option<&Path>, own_exe: Option<&Path>) -> bool {
    let lower = |path: &Path| path.to_string_lossy().to_lowercase();
    pid == std::process::id()
        || path
            .zip(own_exe)
            .is_some_and(|(path, own)| lower(path) == lower(own))
}

/// The PIDs of `list` that are our own, by the facts read so far. Before ending or changing
/// one, the engine asks again with fresh facts.
pub(crate) fn own_pids(list: Option<&ProcessList>) -> HashSet<u32> {
    let own_exe = own_image_path();
    let mut pids = HashSet::from([std::process::id()]);
    if let Some(list) = list {
        pids.extend(list.facts.iter().filter_map(|(identity, facts)| {
            let path = facts.path.as_deref().ok();
            is_own(identity.pid, path, own_exe.as_deref()).then_some(identity.pid)
        }));
    }
    pids
}

/// `%SystemRoot%`, for the critical rules.
pub(crate) fn system_root() -> PathBuf {
    windows_directory().unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// An opened process and the name a dialog lists it under.
pub(super) struct Held {
    pub(super) target: Target,
    pub(super) name: String,
}

pub(super) struct Guard {
    /// Injected so that tests choose which executable is ours.
    own_exe: Option<PathBuf>,
    system_root: PathBuf,
    snapshot: Snapshot,
}

impl Guard {
    pub(super) fn new(own_exe: Option<PathBuf>) -> Self {
        Self {
            own_exe,
            system_root: system_root(),
            snapshot: Snapshot::default(),
        }
    }

    /// A new snapshot of all processes.
    pub(super) fn processes(&mut self) -> Result<Vec<ProcessRecord>, Blocked> {
        self.snapshot.take().map_err(|error| {
            tracing::warn!(%error, "no process snapshot");
            Blocked::Failed
        })
    }

    /// `Gone` if it is not in `processes`, `Refused` if it is critical by its facts read now.
    /// The answer is the name to list it under.
    pub(super) fn check(
        &self,
        identity: ProcessIdentity,
        processes: &[ProcessRecord],
    ) -> Result<String, Blocked> {
        let record = processes
            .iter()
            .find(|record| record.identity == identity)
            .ok_or(Blocked::Gone)?;
        let facts = match facts(identity) {
            Ok(facts) => Some(facts),
            Err(ProcessError::Gone) => return Err(Blocked::Gone),
            // without facts the system names count as critical
            Err(_) => None,
        };
        let path = facts.as_ref().and_then(|facts| facts.path.as_deref().ok());
        let mut own_pids = HashSet::from([std::process::id()]);
        if is_own(record.identity.pid, path, self.own_exe.as_deref()) {
            own_pids.insert(record.identity.pid);
        }
        let guard = rules::Guard {
            own_pids: &own_pids,
            system_root: &self.system_root,
        };
        if rules::is_critical(record, facts.as_ref(), guard) {
            return Err(Blocked::Refused(Refusal::Critical));
        }
        Ok(display_name(record, facts.as_ref()).to_owned())
    }

    /// Checks, then opens a handle that was compared with the identity.
    pub(super) fn open(
        &self,
        identity: ProcessIdentity,
        rights: Rights,
        processes: &[ProcessRecord],
    ) -> Result<Held, Blocked> {
        let name = self.check(identity, processes)?;
        let target = Target::open(identity, rights).map_err(blocked)?;
        Ok(Held { target, name })
    }
}

pub(super) fn blocked(error: ProcessError) -> Blocked {
    match error {
        ProcessError::Gone => Blocked::Gone,
        ProcessError::AccessDenied => Blocked::Refused(Refusal::NoAccess),
        ProcessError::Critical => Blocked::Refused(Refusal::Critical),
        ProcessError::NotApplied | ProcessError::Layout | ProcessError::Os(_) => {
            tracing::warn!(%error, "a process action failed");
            Blocked::Failed
        }
    }
}

#[cfg(test)]
mod tests;
