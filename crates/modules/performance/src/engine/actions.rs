//! The `performance-actions` thread: details, icons, ending, priority, efficiency mode and
//! the shell and clipboard calls.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};

use tt_core::perf::{Priority, ProcessIdentity, Reading, Unavailable};
use tt_win::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};
use tt_win::process::{Icon, ProcessError, Rights};

use super::ending::Ending;
use super::guard::{Guard, blocked};
use super::{Blocked, EndRequest, EndScope, Reply, Report};

/// Icons kept, so that a path is read once.
const MAX_ICONS: usize = 256;

pub(super) enum Command {
    Details(ProcessIdentity),
    Icon(PathBuf, u32),
    Prepare(EndRequest, EndScope),
    Confirm(EndRequest),
    Cancel(EndRequest),
    Priority(ProcessIdentity, Priority),
    Efficiency(ProcessIdentity, bool),
    Reveal(PathBuf),
    TaskManager,
    DeviceManager,
    Copy(String),
}

/// The priority a process had before efficiency mode was switched on. Kept by the module, so
/// that closing the window does not forget it.
pub(crate) type Restores = Arc<Mutex<HashMap<ProcessIdentity, Priority>>>;

#[derive(Default)]
struct Icons {
    known: HashMap<(PathBuf, u32), Option<Icon>>,
    oldest: VecDeque<(PathBuf, u32)>,
}

impl Icons {
    fn get(
        &mut self,
        key: (PathBuf, u32),
        read: impl FnOnce(&(PathBuf, u32)) -> Option<Icon>,
    ) -> Option<Icon> {
        if let Some(icon) = self.known.get(&key) {
            return icon.clone();
        }
        let icon = read(&key);
        if self.known.len() >= MAX_ICONS
            && let Some(old) = self.oldest.pop_front()
        {
            self.known.remove(&old);
        }
        self.oldest.push_back(key.clone());
        self.known.insert(key, icon.clone());
        icon
    }
}

pub(super) struct Actions {
    pub(super) guard: Guard,
    pub(super) ending: Ending,
    pub(super) restores: Restores,
    pub(super) report: Report,
    icons: Icons,
}

impl Actions {
    pub(super) fn new(guard: Guard, restores: Restores, report: Report) -> Self {
        Self {
            guard,
            ending: Ending::default(),
            restores,
            report,
            icons: Icons::default(),
        }
    }

    /// Icons wait behind everything else: there can be hundreds, and the user waits for the
    /// rest. Once stopped, nothing that is still queued is done.
    pub(super) fn run(mut self, commands: Receiver<Command>, stopped: &AtomicBool) {
        let mut urgent = VecDeque::new();
        let mut icons = VecDeque::new();
        loop {
            if urgent.is_empty() && icons.is_empty() {
                let Ok(command) = commands.recv() else {
                    return;
                };
                sort(command, &mut urgent, &mut icons);
            }
            while let Ok(command) = commands.try_recv() {
                sort(command, &mut urgent, &mut icons);
            }
            if stopped.load(Ordering::SeqCst) {
                return;
            }
            let Some(command) = urgent.pop_front().or_else(|| icons.pop_front()) else {
                continue;
            };
            let done = catch_unwind(AssertUnwindSafe(|| self.act(command)));
            match done {
                Ok(Some(reply)) if !stopped.load(Ordering::SeqCst) => (self.report)(reply),
                Ok(_) => {}
                Err(_) => tracing::error!("a Performance action crashed"),
            }
        }
    }

    fn act(&mut self, command: Command) -> Option<Reply> {
        Some(match command {
            Command::Details(process) => Reply::Details(process, details(process)),
            Command::Icon(path, size) => {
                let icon = self.icons.get((path.clone(), size), |(path, size)| {
                    tt_win::process::icon(path, *size).unwrap_or_else(|error| {
                        tracing::debug!(%error, "no icon");
                        None
                    })
                });
                Reply::Icon(path, icon)
            }
            Command::Prepare(request, scope) => {
                self.ending.prepare(&mut self.guard, request, scope)
            }
            Command::Confirm(request) => return self.ending.confirm(&mut self.guard, request),
            Command::Cancel(request) => {
                self.ending.cancel(request);
                return None;
            }
            Command::Priority(process, priority) => {
                Reply::Changed(process, self.set_priority(process, priority))
            }
            Command::Efficiency(process, on) => {
                Reply::Changed(process, self.set_efficiency(process, on))
            }
            Command::Reveal(path) => {
                if let Err(error) = tt_win::shell::reveal_in_explorer(&path) {
                    tracing::warn!(%error, "file location not opened");
                }
                return None;
            }
            Command::TaskManager => {
                if let Err(error) = tt_win::shell::open_task_manager() {
                    tracing::warn!(%error, "Task Manager not opened");
                }
                return None;
            }
            Command::DeviceManager => {
                if let Err(error) = tt_win::shell::open_device_manager() {
                    tracing::warn!(%error, "Device Manager not opened");
                }
                return None;
            }
            Command::Copy(text) => Reply::Copied(copy(text)),
        })
    }

    fn set_priority(
        &mut self,
        process: ProcessIdentity,
        priority: Priority,
    ) -> Result<(), Blocked> {
        let processes = self.guard.processes()?;
        let held = self.guard.open(process, Rights::Change, &processes)?;
        held.target.set_priority(priority).map_err(blocked)
    }

    fn set_efficiency(&mut self, process: ProcessIdentity, on: bool) -> Result<(), Blocked> {
        let processes = self.guard.processes()?;
        let target = self.guard.open(process, Rights::Change, &processes)?.target;
        let mut restores = self.restores.lock().unwrap_or_else(PoisonError::into_inner);
        if on {
            // already on: the priority now is not the one to go back to
            let before = match target.efficiency_mode() {
                Ok(false) => target.priority().ok(),
                _ => None,
            };
            target.set_efficiency(true, None).map_err(blocked)?;
            if let Some(before) = before {
                restores.insert(process, before);
            }
        } else {
            let before = restores.get(&process).copied();
            target.set_efficiency(false, before).map_err(blocked)?;
            restores.remove(&process);
        }
        Ok(())
    }
}

fn sort(command: Command, urgent: &mut VecDeque<Command>, icons: &mut VecDeque<Command>) {
    if matches!(command, Command::Icon(..)) {
        icons.push_back(command);
    } else {
        urgent.push_back(command);
    }
}

fn details(process: ProcessIdentity) -> Reading<tt_core::perf::ProcessDetails> {
    tt_win::process::details(process).map_err(|error| match error {
        ProcessError::Gone => Unavailable::NotReported,
        _ => Unavailable::Failed,
    })
}

/// A normal entry, as if the user had copied it. The text is never logged.
fn copy(text: String) -> bool {
    let items = vec![Item::Text(text)];
    let privacy = Privacy::default();
    clipboard::write(items, Retention::Normal, &privacy, None, READ_TIMEOUT)
        .inspect_err(|error| tracing::warn!(%error, "not copied"))
        .is_ok()
}

#[cfg(test)]
mod tests;
