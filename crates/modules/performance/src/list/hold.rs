//! When the order of the list stays put, so that rows do not move under the user.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tt_core::perf::ProcessIdentity;

use super::sort::Sortable;

/// How long a list key holds the order.
pub const LIST_KEY_HOLD: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default)]
pub struct HoldState {
    pub pointer_over_list: bool,
    pub menu_or_dialog_open: bool,
    pub last_list_key: Option<Instant>,
    /// Ctrl is held: nothing moves by itself.
    pub frozen: bool,
}

impl HoldState {
    pub fn holds(&self, now: Instant) -> bool {
        self.pointer_over_list
            || self.frozen
            || self.menu_or_dialog_open
            || self
                .last_list_key
                .is_some_and(|key| now.saturating_duration_since(key) < LIST_KEY_HOLD)
    }
}

/// Where each process was. Kept by process, not by row, so that an app keeps its place when it
/// turns into a group or back.
#[derive(Clone, Debug, Default)]
pub(super) struct Order {
    pub(super) top: HashMap<ProcessIdentity, usize>,
    pub(super) members: HashMap<ProcessIdentity, usize>,
}

impl Order {
    pub(super) fn of(rows: &[(Sortable, Vec<Sortable>)]) -> Self {
        let mut order = Self::default();
        for (place, (row, members)) in rows.iter().enumerate() {
            order
                .top
                .extend(row.processes.iter().map(|process| (*process, place)));
            for (at, member) in members.iter().enumerate() {
                order
                    .members
                    .extend(member.processes.iter().map(|process| (*process, at)));
            }
        }
        order
    }

    /// Rows without a place go last.
    pub(super) fn place(places: &HashMap<ProcessIdentity, usize>, row: &Sortable) -> usize {
        row.processes
            .iter()
            .filter_map(|process| places.get(process).copied())
            .min()
            .unwrap_or(usize::MAX)
    }
}
