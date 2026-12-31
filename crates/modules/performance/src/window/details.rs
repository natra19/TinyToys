//! The fields of the details panel.

use std::time::{Duration, UNIX_EPOCH};

use tt_core::perf::{
    Account, Priority, ProcessDetails, ProcessFacts, ProcessRecord, Reading, Unavailable,
};

use super::actions::PRIORITIES;
use super::processes::Processes;
use crate::format::{NOT_RESPONDING, bytes, share};
use crate::list::{Row, RowId, RowKind, display_name};
use crate::ui::DetailField;

pub(crate) const COPY_PATH: &str = "proc-copy-path";
pub(crate) const COPY_COMMAND: &str = "proc-copy-command";

/// 100 ns ticks between 1601-01-01 and the Unix epoch.
const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

fn field(label: &str, value: impl Into<String>) -> DetailField {
    DetailField {
        label: label.into(),
        value: value.into().into(),
        copy_id: Default::default(),
        warning: false,
    }
}

/// `Running`, or the warning.
fn status(hung: bool) -> DetailField {
    let value = if hung { NOT_RESPONDING } else { "Running" };
    DetailField {
        warning: hung,
        ..field("Status", value)
    }
}

fn read<T>(value: Reading<T>, text: impl FnOnce(T) -> String) -> String {
    value.map_or_else(Unavailable::message, text)
}

fn started(created: u64) -> Option<String> {
    let ticks = created.checked_sub(UNIX_EPOCH_TICKS)?;
    let at = UNIX_EPOCH.checked_add(Duration::from_nanos(ticks.checked_mul(100)?))?;
    let t = tt_win::clock::local_time(at)?;
    Some(format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    ))
}

fn priority_text(priority: Priority) -> String {
    PRIORITIES
        .iter()
        .find(|(_, _, p)| *p == priority)
        .map_or_else(String::new, |(_, label, _)| (*label).to_owned())
}

/// A field that offers its own copy button when there is something to copy.
fn copyable<T>(
    label: &str,
    value: Reading<T>,
    text: impl FnOnce(T) -> String,
    id: &str,
) -> DetailField {
    let readable = value.is_ok();
    let mut row = field(label, read(value, text));
    if readable {
        row.copy_id = id.into();
    }
    row
}

fn process_fields(
    processes: &Processes,
    record: &ProcessRecord,
    facts: Option<&ProcessFacts>,
    details: Option<&Reading<ProcessDetails>>,
) -> Vec<DetailField> {
    // without facts nothing is known yet, which is not the same as protected
    let missing = Unavailable::NotRead;
    let none = |f: &ProcessFacts| f.description.clone().unwrap_or_else(|| "None".to_owned());
    let path = facts.map_or(Err(missing), |f| f.path.clone());
    // `None` while the answer is on its way
    let detail = |of: &dyn Fn(&ProcessDetails) -> String| match details {
        Some(Ok(d)) => of(d),
        Some(Err(why)) => why.message(),
        None => "Loading...".to_owned(),
    };
    let mut command = field(
        "Command line",
        detail(&|d| read(d.command_line.clone(), |line| line)),
    );
    if details.is_some_and(|d| d.as_ref().is_ok_and(|d| d.command_line.is_ok())) {
        command.copy_id = COPY_COMMAND.into();
    }
    let mut fields = vec![
        field("Name", record.name.clone()),
        field("Description", facts.map_or_else(|| missing.message(), none)),
        status(record.not_responding),
        field("PID", record.identity.pid.to_string()),
        field("Parent", parent_of(processes, record)),
    ];
    fields.extend(owner_fields(facts));
    fields.extend([
        field(
            "Started",
            started(record.identity.created).unwrap_or_else(|| "Not available".to_owned()),
        ),
        copyable(
            "Path",
            path,
            |p| p.to_string_lossy().into_owned(),
            COPY_PATH,
        ),
        command,
    ]);
    fields.extend(use_fields(record));
    fields.push(field(
        "Priority",
        detail(&|d| read(d.priority, priority_text)),
    ));
    let efficiency = |on| if on { "On" } else { "Off" }.to_owned();
    fields.push(field(
        "Efficiency mode",
        detail(&|d| read(d.efficiency_mode, efficiency)),
    ));
    fields
}

fn parent_of(processes: &Processes, record: &ProcessRecord) -> String {
    let listed = processes.current.as_ref().and_then(|c| {
        let mut all = c.list.processes.iter();
        all.find(|p| p.identity.pid == record.parent_pid)
    });
    listed.map_or_else(
        || format!("PID {}", record.parent_pid),
        |p| format!("{} (PID {})", p.name, p.identity.pid),
    )
}

/// Whose the process is.
fn owner_fields(facts: Option<&ProcessFacts>) -> [DetailField; 2] {
    let account = facts.map_or(Err(Unavailable::NotRead), |f| f.account);
    let elevated = facts.map_or(Err(Unavailable::NotRead), |f| f.elevated);
    let whose = |account| {
        match account {
            Account::You => "You",
            Account::System => "System",
            Account::AnotherUser => "Another user",
        }
        .to_owned()
    };
    let yes = |elevated| if elevated { "Yes" } else { "No" }.to_owned();
    [
        field("Account", read(account, whose)),
        field("Elevated", read(elevated, yes)),
    ]
}

/// Counts, memory and I/O from the snapshot.
fn use_fields(record: &ProcessRecord) -> Vec<DetailField> {
    vec![
        field("Threads", record.threads.to_string()),
        field("Handles", record.handles.to_string()),
        field("Private memory", bytes(record.private_bytes)),
        field("Working set", bytes(record.working_set)),
        field("Commit", bytes(record.commit)),
        field("I/O read", bytes(record.io_read_bytes)),
        field("I/O written", bytes(record.io_write_bytes)),
    ]
}

fn group_fields(processes: &Processes, row: &Row, count: usize) -> Vec<DetailField> {
    let records = processes.records_of(&row.id);
    let path = records
        .iter()
        .find_map(|(_, facts)| facts.and_then(|f| f.path.clone().ok()));
    let unread = records.iter().any(|(_, facts)| facts.is_none());
    let path = path.ok_or(if unread {
        Unavailable::NotRead
    } else {
        Unavailable::Protected
    });
    vec![
        status(row.not_responding),
        field("Processes", count.to_string()),
        field("CPU", read(row.cpu, share)),
        field("Memory", read(row.memory, bytes)),
        field("I/O", read(row.io, crate::format::bytes_per_second)),
        field("GPU", read(row.gpu, share)),
        copyable(
            "Path",
            path,
            |p| p.to_string_lossy().into_owned(),
            COPY_PATH,
        ),
    ]
}

/// The title and fields of the panel for the selected row.
pub(crate) fn fields(
    processes: &Processes,
    row: &Row,
    details: Option<&Reading<ProcessDetails>>,
) -> (String, Vec<DetailField>) {
    if let RowKind::Group { count, .. } = row.kind {
        return (row.name.clone(), group_fields(processes, row, count));
    }
    let records = processes.records_of(&row.id);
    let Some((record, facts)) = records.first() else {
        return (row.name.clone(), Vec::new());
    };
    debug_assert!(matches!(row.id, RowId::Process(_)));
    let title = display_name(record, *facts).to_owned();
    (title, process_fields(processes, record, *facts, details))
}
