//! Work off the UI thread. Each job belongs to a [`Slot`]; a newer job in a slot cancels the
//! older one, whose result is then dropped. A panic in a job comes back as [`Crashed`].

#[cfg(test)]
mod tests;

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use crate::window::{Desktop, Reply};
use tt_core::settings::CompareTab;

/// What a job is for. One job per slot counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Slot {
    /// Reading a file and making the viewer of a large input.
    Input,
    Left,
    Right,
    Format,
    Tree,
    Search,
    CopyValue,
    /// Making the viewer of a large input, by pane. Not cancelled by the user: the pane would
    /// stay blank.
    Held(u8),
    /// Indexing the rows of one viewer.
    Index(u8),
    Compare,
}

impl Slot {
    /// The tab whose `Working…` and Cancel the job belongs to.
    fn tab(self) -> CompareTab {
        match self {
            Self::Input | Self::Format | Self::Tree | Self::Search | Self::CopyValue => {
                CompareTab::Format
            }
            // by the viewer's number: panes 0 to 2, result 10, tree 11, differences 20
            Self::Held(0) | Self::Index(0 | 10 | 11) => CompareTab::Format,
            Self::Left | Self::Right | Self::Compare | Self::Held(_) | Self::Index(_) => {
                CompareTab::Compare
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Crashed;

type Outcome = Result<Box<dyn Any + Send>, Crashed>;
type Then = Box<dyn FnOnce(Outcome)>;

#[derive(Default)]
struct State {
    next: u64,
    slots: HashMap<Slot, (u64, Arc<AtomicBool>)>,
    pending: HashMap<u64, Then>,
}

/// The jobs of one open window. Dropping it cancels them all.
pub(crate) struct Jobs {
    desktop: Rc<dyn Desktop>,
    sender: mpsc::Sender<(u64, Outcome)>,
    done: mpsc::Receiver<(u64, Outcome)>,
    state: RefCell<State>,
}

impl Jobs {
    pub(crate) fn new(desktop: Rc<dyn Desktop>) -> Self {
        let (sender, done) = mpsc::channel();
        Self {
            desktop,
            sender,
            done,
            state: RefCell::default(),
        }
    }

    /// Runs `work` on the worker and `then` with its result on the UI thread, unless the slot
    /// was given another job or cancelled in between. `then` must not keep the window alive.
    pub(crate) fn submit<T: Send + 'static>(
        &self,
        slot: Slot,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
        then: impl FnOnce(Result<T, Crashed>) + 'static,
    ) {
        self.cancel(slot);
        let flag = Arc::new(AtomicBool::new(false));
        let id = {
            let mut state = self.state.borrow_mut();
            state.next += 1;
            let id = state.next;
            state.slots.insert(slot, (id, flag.clone()));
            let typed = move |outcome: Outcome| {
                let value = outcome.and_then(|any| any.downcast::<T>().map_err(|_| Crashed));
                then(value.map(|boxed| *boxed));
            };
            state.pending.insert(id, Box::new(typed));
            id
        };
        let sender = self.sender.clone();
        let report = self.desktop.reporter();
        self.desktop.run(Box::new(move || {
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let outcome = catch_unwind(AssertUnwindSafe(|| work(&flag)))
                .map(|value| Box::new(value) as Box<dyn Any + Send>)
                .map_err(|_| Crashed);
            // fails when the window is gone: the result is then freed here
            if sender.send((id, outcome)).is_ok() {
                report(Reply::JobsDone);
            }
        }));
    }

    /// Hands over the finished results.
    pub(crate) fn drain(&self) {
        while let Ok((id, outcome)) = self.done.try_recv() {
            let then = {
                let mut state = self.state.borrow_mut();
                state.slots.retain(|_, (current, _)| *current != id);
                state.pending.remove(&id)
            };
            match then {
                Some(then) => then(outcome),
                None => self.discard(outcome),
            }
        }
    }

    pub(crate) fn cancel(&self, slot: Slot) {
        let then = {
            let mut state = self.state.borrow_mut();
            let Some((id, flag)) = state.slots.remove(&slot) else {
                return;
            };
            flag.store(true, Ordering::Relaxed);
            state.pending.remove(&id)
        };
        // dropped outside the borrow: it may hold things that call back
        drop(then);
    }

    /// What the Cancel button of a tab stops: its work, but not the viewers of the inputs.
    pub(crate) fn cancel_work(&self, tab: CompareTab) {
        let slots: Vec<Slot> = self.state.borrow().slots.keys().copied().collect();
        slots
            .into_iter()
            .filter(|slot| slot.tab() == tab)
            .filter(|slot| !matches!(slot, Slot::Held(_) | Slot::Index(_)))
            .for_each(|slot| self.cancel(slot));
    }

    pub(crate) fn cancel_all(&self) {
        let slots: Vec<Slot> = self.state.borrow().slots.keys().copied().collect();
        slots.into_iter().for_each(|slot| self.cancel(slot));
    }

    /// Something was asked for and has not arrived.
    pub(crate) fn busy(&self) -> bool {
        !self.state.borrow().slots.is_empty()
    }

    pub(crate) fn busy_on(&self, tab: CompareTab) -> bool {
        self.state
            .borrow()
            .slots
            .keys()
            .any(|slot| slot.tab() == tab)
    }

    /// Frees something large on the worker.
    pub(crate) fn discard(&self, value: impl Send + 'static) {
        self.desktop.run(Box::new(move || drop(value)));
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.cancel_all();
    }
}
