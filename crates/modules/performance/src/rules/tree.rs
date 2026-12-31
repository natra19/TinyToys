//! Which processes "End process tree" ends, and in which order.

use std::collections::{HashSet, VecDeque};

use tt_core::perf::{ProcessIdentity, ProcessRecord};

/// The root and its descendants, the root first. A child counts only if it started after its
/// parent, since parent PIDs are reused.
pub fn collect_tree(root: ProcessIdentity, processes: &[ProcessRecord]) -> Vec<ProcessIdentity> {
    if !processes.iter().any(|record| record.identity == root) {
        return Vec::new();
    }
    let mut found = vec![root];
    let mut seen = HashSet::from([root]);
    let mut queue = VecDeque::from([root]);
    while let Some(parent) = queue.pop_front() {
        if parent.pid == 0 {
            continue;
        }
        for record in processes {
            let child = record.identity;
            let is_child = record.parent_pid == parent.pid && child.created > parent.created;
            if is_child && seen.insert(child) {
                found.push(child);
                queue.push_back(child);
            }
        }
    }
    found
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EndPlan {
    /// In the order to end them.
    pub targets: Vec<ProcessIdentity>,
    /// Critical or inaccessible members, counted in the result message.
    pub skipped: usize,
}

/// Leaves out the members that must not or cannot be ended, keeping the order.
pub fn plan_end(members: &[ProcessIdentity], can_end: impl Fn(ProcessIdentity) -> bool) -> EndPlan {
    let targets: Vec<ProcessIdentity> = members
        .iter()
        .copied()
        .filter(|member| can_end(*member))
        .collect();
    EndPlan {
        skipped: members.len() - targets.len(),
        targets,
    }
}
