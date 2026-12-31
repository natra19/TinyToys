//! The Processes tab: the newest snapshot, the chosen rows and the model the list shows.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use slint::{Image, SharedString, VecModel};
use tt_core::perf::{
    ProcessFacts, ProcessIdentity, ProcessList, ProcessRecord, Reading, Totals, Unavailable,
};

use super::heat::{Column, heat};
use super::performance::sync;
use crate::format::{
    MISSING, NOT_RESPONDING, bytes, bytes_per_second, percent, row_name, share, used_of,
};
use crate::list::{
    HoldState, ListState, ListView, Row, RowId, RowKind, Snapshot, Status, display_name, group_key,
};
use crate::rates::{Previous, ProcessRates, process_rates};
use crate::ui::{ProcData, ProcRow};

/// The newest list that could be read, with its rates.
pub(crate) struct Current {
    pub(crate) list: ProcessList,
    pub(crate) rates: HashMap<ProcessIdentity, ProcessRates>,
    pub(crate) at: Instant,
}

pub(crate) struct Processes {
    pub(crate) chosen: ListState,
    pub(crate) current: Option<Current>,
    pub(crate) view: ListView,
    pub(crate) hold: HoldState,
    pub(crate) totals: Option<Totals>,
    /// The last read failed: the list shown is old.
    pub(crate) stale: bool,
    /// Executable to icon; `None` while asked for or when there is none.
    pub(crate) icons: HashMap<PathBuf, Option<Image>>,
    pub(crate) model: Rc<VecModel<ProcRow>>,
}

impl Processes {
    pub(crate) fn new(grouped: bool) -> Self {
        Self {
            chosen: ListState::new(grouped),
            current: None,
            view: ListView::default(),
            hold: HoldState::default(),
            totals: None,
            stale: false,
            icons: HashMap::new(),
            model: Rc::default(),
        }
    }

    /// Takes the processes of one sample.
    pub(crate) fn take(&mut self, at: Instant, read: Reading<ProcessList>) {
        let Ok(list) = read else {
            self.stale = true;
            return;
        };
        let previous = self.current.as_ref().map(|c| Previous {
            processes: &c.list.processes,
            at: c.at,
        });
        let rates = process_rates(previous, &list, at);
        self.stale = false;
        self.current = Some(Current { list, rates, at });
    }

    /// Recomputes the rows from what is chosen.
    pub(crate) fn rebuild(&mut self, now: Instant) {
        let hold = self.hold.holds(now);
        let Some(current) = &self.current else {
            self.view = ListView::default();
            return;
        };
        let snapshot = Snapshot {
            list: &current.list,
            rates: &current.rates,
        };
        self.view = self.chosen.rows(snapshot, hold);
    }

    pub(crate) fn toggle(&mut self, id: &RowId) {
        let (RowId::Group(key), Some(current)) = (id, &self.current) else {
            return;
        };
        let snapshot = Snapshot {
            list: &current.list,
            rates: &current.rates,
        };
        self.chosen.toggle(key, snapshot);
    }

    pub(crate) fn selected_row(&self) -> Option<&Row> {
        self.view.selected.and_then(|at| self.view.rows.get(at))
    }

    /// Paths with no icon asked for yet.
    pub(crate) fn wanted_icons(&mut self) -> Vec<PathBuf> {
        let mut wanted = Vec::new();
        for row in &self.view.rows {
            if let Some(path) = &row.path
                && !self.icons.contains_key(path)
            {
                self.icons.insert(path.clone(), None);
                wanted.push(path.clone());
            }
        }
        wanted
    }

    pub(crate) fn records_of(&self, id: &RowId) -> Vec<(&ProcessRecord, Option<&ProcessFacts>)> {
        let Some(current) = &self.current else {
            return Vec::new();
        };
        let list = &current.list;
        list.processes
            .iter()
            .filter_map(|record| {
                let facts = list.facts.get(&record.identity).map(AsRef::as_ref);
                let wanted = match id {
                    RowId::Process(identity) => record.identity == *identity,
                    RowId::Group(key) => group_key(record, facts) == *key,
                };
                wanted.then_some((record, facts))
            })
            .collect()
    }

    /// The name shown for a process, and its image name.
    pub(crate) fn names_of(&self, identity: ProcessIdentity) -> Option<(String, String)> {
        let records = self.records_of(&RowId::Process(identity));
        let (record, facts) = records.first()?;
        Some((display_name(record, *facts).to_owned(), record.name.clone()))
    }

    /// Writes the rows and the totals block.
    pub(crate) fn show(&self, data: &ProcData<'_>, paused: bool) {
        sync(
            &self.model,
            self.view.rows.iter().map(|r| self.row(r)).collect(),
        );
        data.set_selected(self.view.selected.map_or(-1, |at| at as i32));
        data.set_has_selection(self.view.selected.is_some());
        data.set_paused(paused);
        data.set_stale_text(if self.stale {
            crate::rules::LIST_UNREADABLE.into()
        } else {
            SharedString::new()
        });
        let loading = self.current.is_none() && !self.stale;
        data.set_loading_text(if loading { "Loading..." } else { "" }.into());
        let empty = self.current.is_some() && self.view.rows.is_empty();
        data.set_empty_text(if empty { "No matching processes" } else { "" }.into());
        self.show_status(data, paused);
    }

    fn show_status(&self, data: &ProcData<'_>, paused: bool) {
        let totals = self.totals.unwrap_or(Totals {
            cpu_percent: Err(Unavailable::NotMeasuredYet),
            memory_used: Err(Unavailable::NotMeasuredYet),
            memory_total: Err(Unavailable::NotMeasuredYet),
        });
        let status = self
            .current
            .as_ref()
            .map(|c| Status::new(&c.list, totals, paused));
        let count = status.map_or_else(
            || format!("{MISSING} processes"),
            |status| match status.processes {
                1 => "1 process".to_owned(),
                count => format!("{count} processes"),
            },
        );
        let cpu = totals
            .cpu_percent
            .map_or_else(|_| MISSING.to_owned(), percent);
        let memory = totals.memory_used.map_or_else(
            |_| MISSING.to_owned(),
            |used| used_of(used, totals.memory_total),
        );
        let paused_word = if paused { ", Paused" } else { "" };
        data.set_status_label(format!("{count}, CPU {cpu}, Memory {memory}{paused_word}").into());
        let (number, word) = count.split_once(' ').unwrap_or((&count, ""));
        data.set_total_count(number.into());
        data.set_total_count_word(word.into());
        let (used, rest) = memory.split_once(' ').unwrap_or((&memory, ""));
        data.set_total_memory(used.into());
        data.set_total_memory_rest(rest.into());
        data.set_total_cpu(cpu.into());
        let cpu_share = totals.cpu_percent.map_or(0.0, |cpu| cpu / 100.0);
        data.set_total_cpu_share(cpu_share.clamp(0.0, 1.0));
        let memory_share = match (totals.memory_used, totals.memory_total) {
            (Ok(used), Ok(total)) if total > 0 => (used as f64 / total as f64) as f32,
            _ => 0.0,
        };
        data.set_total_memory_share(memory_share.clamp(0.0, 1.0));
    }

    fn row(&self, row: &Row) -> ProcRow {
        let cell = |value: Reading<String>| match value {
            Ok(text) => (SharedString::from(text), SharedString::new()),
            Err(reason) => (MISSING.into(), reason.hint().into()),
        };
        let (cpu, cpu_hint) = cell(row.cpu.map(share));
        let (memory, memory_hint) = cell(row.memory.map(bytes));
        let (io, io_hint) = cell(row.io.map(bytes_per_second));
        let (gpu, gpu_hint) = cell(row.gpu.map(share));
        let mut hints: Vec<SharedString> = Vec::new();
        for hint in [&cpu_hint, &memory_hint, &io_hint, &gpu_hint] {
            if !hint.is_empty() && !hints.contains(hint) {
                hints.push(hint.clone());
            }
        }
        let name = row_name(row);
        let pid = row.pid.map(|p| p.to_string()).unwrap_or_default();
        let spoken = match row.not_responding {
            true => format!("{name} · {NOT_RESPONDING}"),
            false => name.clone(),
        };
        let label = spoken_label(&spoken, &pid, [&cpu, &memory, &io, &gpu]);
        let icon = row.path.as_ref().and_then(|p| self.icons.get(p)?.clone());
        let (group, expanded) = match row.kind {
            RowKind::Group { expanded, .. } => (true, expanded),
            RowKind::Process | RowKind::Member => (false, false),
        };
        ProcRow {
            id: row_id(row).into(),
            name: name.into(),
            pid: pid.into(),
            cpu,
            memory,
            io,
            gpu,
            cpu_hint,
            memory_hint,
            cpu_heat: heat(Column::Cpu, row.cpu.map(f64::from)),
            memory_heat: heat(Column::Memory, row.memory.map(|v| v as f64)),
            io_heat: heat(Column::Io, row.io),
            gpu_heat: heat(Column::Gpu, row.gpu.map(f64::from)),
            io_hint,
            gpu_hint,
            label: label.into(),
            description: hints
                .iter()
                .map(SharedString::as_str)
                .collect::<Vec<_>>()
                .join(" ")
                .into(),
            has_icon: icon.is_some(),
            icon: icon.unwrap_or_default(),
            group,
            expanded,
            member: row.kind == RowKind::Member,
            hung: row.not_responding,
        }
    }

    pub(crate) fn members_of(&self, id: &RowId) -> HashSet<ProcessIdentity> {
        self.records_of(id)
            .into_iter()
            .map(|(record, _)| record.identity)
            .collect()
    }
}

/// What a row says: the name, the PID and every value.
fn spoken_label(name: &str, pid: &str, values: [&SharedString; 4]) -> String {
    let mut label = vec![name.to_owned()];
    if !pid.is_empty() {
        label.push(format!("PID {pid}"));
    }
    for (title, value) in ["CPU", "Memory", "I/O", "GPU"].into_iter().zip(values) {
        label.push(if value.as_str() == MISSING {
            format!("{title} not available")
        } else {
            format!("{title} {value}")
        });
    }
    label.join(", ")
}

/// `proc-row-<pid>`, or `proc-group-<key hash>`.
pub(crate) fn row_id(row: &Row) -> String {
    match &row.id {
        RowId::Process(identity) => format!("proc-row-{}", identity.pid),
        RowId::Group(key) => {
            let mut hasher = DefaultHasher::new();
            key.hash(&mut hasher);
            format!("proc-group-{:x}", hasher.finish())
        }
    }
}
