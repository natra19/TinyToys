//! End task and End process tree. Nothing is ended except through a handle that was checked
//! against the identity and against the critical rules, and only for the pending request.

use tt_core::perf::{ProcessIdentity, ProcessRecord};
use tt_win::process::{ProcessError, Rights};

use super::guard::{Guard, Held, blocked};
use super::{Blocked, EndRequest, EndScope, Reply};
use crate::rules::collect_tree;

/// What a confirmation dialog is about. Dropping it closes the handles and ends nothing.
struct Pending {
    request: EndRequest,
    /// The root, for a tree.
    tree: Option<ProcessIdentity>,
    /// Every member found when the dialog opened, the skipped ones too.
    members: Vec<ProcessIdentity>,
    held: Vec<Held>,
}

/// The members that can be ended, in the order given.
struct Opened {
    held: Vec<Held>,
    skipped: usize,
    /// Why the first skipped member was skipped.
    refusal: Option<Blocked>,
}

#[derive(Default)]
pub(super) struct Ending(Option<Pending>);

impl Ending {
    /// Replaces the pending request.
    pub(super) fn prepare(
        &mut self,
        guard: &mut Guard,
        request: EndRequest,
        scope: EndScope,
    ) -> Reply {
        self.0 = None;
        match Self::collect(guard, request, scope) {
            Ok(pending) => {
                let listed = pending
                    .held
                    .iter()
                    .map(|held| (held.target.identity(), held.name.clone()))
                    .collect();
                self.0 = Some(pending);
                Reply::EndReady(request, listed)
            }
            Err(reason) => Reply::EndBlocked(request, reason),
        }
    }

    fn collect(
        guard: &mut Guard,
        request: EndRequest,
        scope: EndScope,
    ) -> Result<Pending, Blocked> {
        let processes = guard.processes()?;
        let (tree, members, held) = match scope {
            EndScope::Tasks(members) => (None, members, Vec::new()),
            EndScope::Tree(root) => {
                // the root decides whether there is a tree at all
                let held = guard.open(root, Rights::End, &processes)?;
                (Some(root), collect_tree(root, &processes), vec![held])
            }
        };
        let opened = open(guard, &members, &processes, held);
        if opened.held.is_empty() {
            return Err(opened.refusal.unwrap_or(Blocked::Gone));
        }
        Ok(Pending {
            request,
            tree,
            members,
            held: opened.held,
        })
    }

    pub(super) fn cancel(&mut self, request: EndRequest) {
        if self.is(request) {
            self.0 = None;
        }
    }

    /// Acts once, and only on the pending request; `None` for any other id.
    pub(super) fn confirm(&mut self, guard: &mut Guard, request: EndRequest) -> Option<Reply> {
        if !self.is(request) {
            return None;
        }
        let pending = self.0.take()?;
        let done = end(guard, pending);
        Some(match done {
            // all of them exited by themselves
            Ok((0, 0)) => Reply::EndBlocked(request, Blocked::Gone),
            Ok((ended, not_ended)) => Reply::Ended {
                request,
                ended,
                not_ended,
            },
            Err(reason) => Reply::EndBlocked(request, reason),
        })
    }

    fn is(&self, request: EndRequest) -> bool {
        self.0
            .as_ref()
            .is_some_and(|pending| pending.request == request)
    }
}

/// Opens and checks `members`, taking the handles already held for them.
fn open(
    guard: &Guard,
    members: &[ProcessIdentity],
    processes: &[ProcessRecord],
    mut held: Vec<Held>,
) -> Opened {
    let mut opened = Opened {
        held: Vec::new(),
        skipped: 0,
        refusal: None,
    };
    let mut seen = std::collections::HashSet::new();
    for &identity in members {
        if !seen.insert(identity) {
            continue;
        }
        let at = held.iter().position(|h| h.target.identity() == identity);
        let result = match at {
            Some(at) => {
                let held = held.swap_remove(at);
                guard.check(identity, processes).map(|_| held)
            }
            None => guard.open(identity, Rights::End, processes),
        };
        match result {
            Ok(held) => opened.held.push(held),
            // it exited by itself: neither ended nor failed
            Err(Blocked::Gone) => {}
            Err(reason) => {
                opened.skipped += 1;
                opened.refusal.get_or_insert(reason);
            }
        }
    }
    opened
}

/// Returns how many were ended and how many were not. For a tree these are the members the
/// dialog named and those of the tree collected again now, the root first.
fn end(guard: &mut Guard, pending: Pending) -> Result<(usize, usize), Blocked> {
    let processes = guard.processes()?;
    let mut members = pending.members;
    if let Some(root) = pending.tree {
        members.extend(collect_tree(root, &processes));
    }
    // every handle is opened and checked before the first process is ended
    let opened = open(guard, &members, &processes, pending.held);
    let (ended, failed) = tally(opened.held.iter().map(|held| held.target.end()));
    Ok((ended, opened.skipped + failed))
}

/// Counts the ended and the failed. The members were running when confirmed, so one found
/// exiting (`Gone`), for example because the root took it along, counts as ended.
fn tally(results: impl Iterator<Item = Result<(), ProcessError>>) -> (usize, usize) {
    let (mut ended, mut failed) = (0, 0);
    for result in results {
        match result {
            Ok(()) | Err(ProcessError::Gone) => ended += 1,
            Err(error) => {
                blocked(error);
                failed += 1;
            }
        }
    }
    (ended, failed)
}

#[cfg(test)]
mod tests;
