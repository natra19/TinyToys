//! Processes as the sampler reports them.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use super::Reading;

/// A process. A PID alone is reused by Windows, so the creation time is part of the identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// FILETIME ticks (100 ns since 1601).
    pub created: u64,
}

/// One row of the system snapshot. CPU time and I/O are cumulative since the process started.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProcessRecord {
    pub identity: ProcessIdentity,
    pub parent_pid: u32,
    pub session_id: u32,
    /// The image file name, for example `explorer.exe`.
    pub name: String,
    /// Kernel plus user time in 100 ns ticks.
    pub cpu_ticks: u64,
    pub private_working_set: u64,
    pub working_set: u64,
    pub commit: u64,
    pub private_bytes: u64,
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub threads: u32,
    pub handles: u32,
    pub base_priority: i32,
    /// Owns a visible top-level window.
    pub has_window: bool,
    /// One of its app windows stopped answering. Read only with the full process list.
    pub not_responding: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    You,
    System,
    AnotherUser,
}

/// What rarely changes about a process and needs a process handle to read.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessFacts {
    pub path: Reading<PathBuf>,
    /// The file description of the version info.
    pub description: Option<String>,
    pub account: Reading<Account>,
    pub elevated: Reading<bool>,
    /// `IsProcessCritical` reports it.
    pub critical: bool,
    /// Whether the rights to end and change the process can be opened.
    pub access: Reading<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

/// Read only for the process whose details are shown. The command line may hold secrets:
/// never log it.
#[derive(Clone, PartialEq, Eq)]
pub struct ProcessDetails {
    pub command_line: Reading<String>,
    pub priority: Reading<Priority>,
    pub efficiency_mode: Reading<bool>,
}

impl std::fmt::Debug for ProcessDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessDetails")
            .field("priority", &self.priority)
            .field("efficiency_mode", &self.efficiency_mode)
            .finish_non_exhaustive()
    }
}

/// Leaves out the name.
impl std::fmt::Debug for ProcessRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessRecord")
            .field("identity", &self.identity)
            .field("parent_pid", &self.parent_pid)
            .finish_non_exhaustive()
    }
}

/// Leaves out the path and the description.
impl std::fmt::Debug for ProcessFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessFacts")
            .field("critical", &self.critical)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

/// GPU use of one process: engine type (`3D`, `Copy`, ...) to the sum of its counters, percent.
pub type GpuEngines = BTreeMap<String, f32>;

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessList {
    pub processes: Vec<ProcessRecord>,
    /// Missing entries mean the facts are not read yet. A plain snapshot has none, and its
    /// `gpu` is `Err(NotReported)`.
    pub facts: HashMap<ProcessIdentity, Arc<ProcessFacts>>,
    /// By PID. A PID that is not listed uses no GPU.
    pub gpu: Reading<HashMap<u32, GpuEngines>>,
    pub logical_processors: u32,
}
