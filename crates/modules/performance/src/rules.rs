//! What may be done to a process, and the messages about it.

use std::collections::HashSet;
use std::path::Path;

use tt_core::perf::{ProcessFacts, ProcessRecord, Unavailable};

mod outcome;
mod tree;

pub use outcome::{CLIPBOARD_BUSY, LIST_UNREADABLE, PROCESS_GONE, change_failed, end_result};
pub use tree::{EndPlan, collect_tree, plan_end};

/// Never ended or changed when they run from System32 or their path cannot be read.
const SYSTEM_NAMES: [&str; 11] = [
    "System",
    "Registry",
    "Memory Compression",
    "Secure System",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "dwm.exe",
];

/// What the critical check needs from outside the process.
#[derive(Clone, Copy, Debug)]
pub struct Guard<'a> {
    /// TinyToys itself and its helpers.
    pub own_pids: &'a HashSet<u32>,
    /// `%SystemRoot%`.
    pub system_root: &'a Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    EndTask,
    EndTree,
    SetPriority,
    EfficiencyMode,
    OpenFileLocation,
    Copy,
    CopyPath,
    CopyCommandLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Critical,
    /// The rights to end or change it cannot be opened: offer Task Manager.
    NoAccess,
    /// There is no path or command line to use.
    Unreadable(Unavailable),
    /// Not offered on a group row.
    Group,
    /// The process exited.
    Gone,
}

impl Refusal {
    /// The description of the disabled action and the body of its dialog.
    pub fn reason(self) -> String {
        match self {
            Self::Critical => "Windows needs this process. TinyToys won't end it.".to_owned(),
            Self::NoAccess => "Windows doesn't let TinyToys end this process. It runs as \
                               administrator or is protected."
                .to_owned(),
            Self::Unreadable(reason) => reason.message(),
            Self::Group => "Not available for a group.".to_owned(),
            Self::Gone => PROCESS_GONE.to_owned(),
        }
    }
}

/// Whether Windows or TinyToys needs the process.
pub fn is_critical(record: &ProcessRecord, facts: Option<&ProcessFacts>, guard: Guard<'_>) -> bool {
    let pid = record.identity.pid;
    if pid == 0 || pid == 4 || guard.own_pids.contains(&pid) {
        return true;
    }
    if facts.is_some_and(|facts| facts.critical) {
        return true;
    }
    let named = SYSTEM_NAMES
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&record.name));
    named
        && match facts.map(|facts| &facts.path) {
            Some(Ok(path)) => in_system32(path, guard.system_root),
            _ => true,
        }
}

fn in_system32(path: &Path, system_root: &Path) -> bool {
    let lower = |path: &Path| path.to_string_lossy().to_lowercase();
    let system32 = system_root.join("System32");
    path.parent()
        .is_some_and(|parent| lower(parent) == lower(&system32))
}

/// Whether `action` works on one process. Actions that only read are allowed on any process.
/// Unread facts refuse nothing about rights: the engine reads them fresh and checks the
/// identity, the critical rules and the rights before it ends or changes anything.
pub fn allowed(
    action: Action,
    record: &ProcessRecord,
    facts: Option<&ProcessFacts>,
    guard: Guard<'_>,
) -> Result<(), Refusal> {
    let path = || match facts.map(|facts| &facts.path) {
        Some(Ok(_)) => Ok(()),
        Some(Err(reason)) => Err(Refusal::Unreadable(*reason)),
        None => Err(Refusal::Unreadable(Unavailable::NotRead)),
    };
    match action {
        Action::EndTask | Action::EndTree | Action::SetPriority | Action::EfficiencyMode => {
            if is_critical(record, facts, guard) {
                Err(Refusal::Critical)
            } else if facts.is_some_and(|facts| facts.access.is_err()) {
                Err(Refusal::NoAccess)
            } else {
                Ok(())
            }
        }
        // The command line needs the same rights as the path.
        Action::OpenFileLocation | Action::CopyPath | Action::CopyCommandLine => path(),
        Action::Copy => Ok(()),
    }
}

/// Whether `action` works on a group row. End task works if any member can be ended.
pub fn allowed_on_group(
    action: Action,
    members: &[(&ProcessRecord, Option<&ProcessFacts>)],
    guard: Guard<'_>,
) -> Result<(), Refusal> {
    match action {
        Action::EndTask | Action::OpenFileLocation | Action::CopyPath => {
            let mut refusal = Refusal::Critical;
            for (record, facts) in members {
                match allowed(action, record, *facts, guard) {
                    Ok(()) => return Ok(()),
                    Err(other) if other != Refusal::Critical => refusal = other,
                    Err(_) => {}
                }
            }
            Err(refusal)
        }
        Action::Copy => Ok(()),
        Action::EndTree
        | Action::SetPriority
        | Action::EfficiencyMode
        | Action::CopyCommandLine => Err(Refusal::Group),
    }
}

#[cfg(test)]
mod tests;
