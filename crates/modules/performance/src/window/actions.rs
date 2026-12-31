//! What may be done to the selected row: the rules, and the context menu that shows them.

use std::path::PathBuf;

use slint::{ModelRc, SharedString, VecModel};
use tt_core::perf::{Priority, ProcessDetails, Reading};

use super::processes::Processes;
use crate::engine::{own_pids, system_root};
use crate::list::RowId;
use crate::rules::{Action, Guard, Refusal, allowed, allowed_on_group};
use crate::ui::{MenuItem, MenuSubItem};

pub(crate) const PRIORITIES: [(&str, &str, Priority); 5] = [
    ("prio-low", "Low", Priority::Low),
    ("prio-below", "Below normal", Priority::BelowNormal),
    ("prio-normal", "Normal", Priority::Normal),
    ("prio-above", "Above normal", Priority::AboveNormal),
    ("prio-high", "High", Priority::High),
];

/// What the critical check needs.
pub(crate) struct Protection {
    system_root: PathBuf,
}

impl Protection {
    pub(crate) fn of_this_pc() -> Self {
        Self {
            system_root: system_root(),
        }
    }

    pub(crate) fn check(
        &self,
        processes: &Processes,
        row: &RowId,
        action: Action,
    ) -> Result<(), Refusal> {
        let records = processes.records_of(row);
        let guard = Guard {
            own_pids: &own_pids(processes.current.as_ref().map(|c| &c.list)),
            system_root: &self.system_root,
        };
        if records.is_empty() {
            return Err(Refusal::Gone);
        }
        match row {
            RowId::Group(_) => allowed_on_group(action, &records, guard),
            RowId::Process(_) => match records.first() {
                Some((record, facts)) => allowed(action, record, *facts, guard),
                None => Err(Refusal::Gone),
            },
        }
    }
}

/// Why a disabled action is disabled, or nothing.
pub(crate) fn reason(check: Result<(), Refusal>) -> (bool, String) {
    match check {
        Ok(()) => (true, String::new()),
        Err(refusal) => (false, refusal.reason()),
    }
}

fn item(id: &str, label: &str, shortcut: &str, (enabled, reason): (bool, String)) -> MenuItem {
    MenuItem {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled,
        reason: reason.into(),
        ..MenuItem::default()
    }
}

fn separator() -> MenuItem {
    MenuItem {
        separator: true,
        ..MenuItem::default()
    }
}

fn priority_item(check: (bool, String), details: Option<&Reading<ProcessDetails>>) -> MenuItem {
    let priority = details.and_then(|d| d.as_ref().ok()).map(|d| d.priority);
    let mut entry = item("priority", "Set priority", "", check);
    if entry.enabled {
        let children: Vec<MenuSubItem> = PRIORITIES
            .iter()
            .map(|&(id, label, value)| MenuSubItem {
                id: id.into(),
                label: label.into(),
                checkable: true,
                checked: priority == Some(Ok(value)),
                enabled: true,
                reason: SharedString::new(),
            })
            .collect();
        entry.children = ModelRc::new(VecModel::from(children));
    }
    entry
}

fn efficiency_item(check: (bool, String), details: Option<&Reading<ProcessDetails>>) -> MenuItem {
    let mut entry = item("eco", "Efficiency mode", "", check);
    entry.checkable = true;
    if entry.enabled {
        match details.map(|d| d.as_ref().map(|d| d.efficiency_mode)) {
            Some(Ok(Ok(on))) => entry.checked = on,
            Some(Ok(Err(why))) | Some(Err(&why)) => {
                entry.enabled = false;
                entry.reason = why.message().into();
            }
            None => {
                entry.enabled = false;
                entry.reason = "Loading...".into();
            }
        }
    }
    entry
}

/// The menu of one row. `details` is what was read about its process, if anything yet.
pub(crate) fn menu(
    protection: &Protection,
    processes: &Processes,
    row: &RowId,
    details: Option<&Reading<ProcessDetails>>,
) -> Vec<MenuItem> {
    let check = |action| reason(protection.check(processes, row, action));
    let always = (true, String::new());
    let set_priority = priority_item(check(Action::SetPriority), details);
    let efficiency = efficiency_item(check(Action::EfficiencyMode), details);
    vec![
        item("end", "End task", "Del", check(Action::EndTask)),
        item(
            "tree",
            "End process tree",
            "Shift+Del",
            check(Action::EndTree),
        ),
        separator(),
        set_priority,
        efficiency,
        separator(),
        item(
            "open",
            "Open file location",
            "",
            check(Action::OpenFileLocation),
        ),
        item("copy", "Copy", "Ctrl+C", always.clone()),
        item("copy-path", "Copy path", "", check(Action::CopyPath)),
        item(
            "copy-command",
            "Copy command line",
            "",
            check(Action::CopyCommandLine),
        ),
        item("details", "Details", "Enter", always),
    ]
}
