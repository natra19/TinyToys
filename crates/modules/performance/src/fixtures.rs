//! Processes for the unit tests.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tt_core::perf::{
    Account, ProcessFacts, ProcessIdentity, ProcessList, ProcessRecord, Unavailable,
};

pub(crate) fn id(pid: u32) -> ProcessIdentity {
    ProcessIdentity {
        pid,
        created: u64::from(pid) * 10,
    }
}

pub(crate) fn record(pid: u32, name: &str) -> ProcessRecord {
    ProcessRecord {
        identity: id(pid),
        session_id: 1,
        name: name.to_owned(),
        ..ProcessRecord::default()
    }
}

pub(crate) fn facts(path: &str) -> ProcessFacts {
    ProcessFacts {
        path: if path.is_empty() {
            Err(Unavailable::Protected)
        } else {
            Ok(PathBuf::from(path))
        },
        description: None,
        account: Ok(Account::You),
        elevated: Ok(false),
        critical: false,
        access: Ok(()),
    }
}

pub(crate) fn process_list(processes: Vec<ProcessRecord>) -> ProcessList {
    ProcessList {
        processes,
        facts: HashMap::new(),
        gpu: Ok(HashMap::new()),
        logical_processors: 4,
    }
}

pub(crate) fn with_facts(mut list: ProcessList, pid: u32, facts: ProcessFacts) -> ProcessList {
    list.facts.insert(id(pid), Arc::new(facts));
    list
}
