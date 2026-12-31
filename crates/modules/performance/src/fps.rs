//! FPS access control: holds the current [`FpsAccess`], reads the membership when asked and
//! changes it on a worker thread, one change at a time. Nothing polls.
//!
//! A worker is never joined: it may wait for the Windows prompt for minutes. If the app quits
//! meanwhile the process ends it, and `net.exe` finishes on its own. The flag that allows a
//! removal is saved before the add starts, so it is not lost then.

mod source;
mod worker;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tt_core::perf::fps::{
    AccessChange, FpsAccess, FpsStep, Membership, added_by_app_after_read, added_by_app_before_add,
    may_capture,
};
use tt_win::fps_access::Outcome;

pub use source::AccessApi;
pub use worker::{Post, Reply};

use worker::Answer;

/// What the capture for the overlay says, while it runs or after it gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureStatus {
    NoGame,
    Capturing,
    StartFailed,
    Stopped,
}

/// Something on this PC that failed, which the access state alone would tell wrongly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The group membership could not be read.
    Unread,
    /// The settings could not be written, so nothing was added.
    NotSaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FpsSnapshot {
    /// `None` until Windows was read for the first time.
    pub access: Option<FpsAccess>,
    /// `None` while nothing is captured.
    pub capture: Option<CaptureStatus>,
    /// TinyToys may offer to remove the access.
    pub added_by_app: bool,
    /// Frames can be captured; see [`may_capture`].
    pub usable: bool,
    pub problem: Option<Problem>,
}

/// Writes the persisted flag; false if it did not reach the disk.
type Save = Rc<dyn Fn(bool) -> bool>;
type Listener = Rc<dyn Fn(FpsSnapshot)>;

#[derive(Default)]
struct State {
    membership: Option<Membership>,
    /// The last read failed and nothing is known from before.
    unreadable: bool,
    /// What the last change failed on.
    problem: Option<Problem>,
    step: FpsStep,
    last: Option<AccessChange>,
    capture: Option<CaptureStatus>,
    added: bool,
    /// Moves when a change starts and ends: older reads are dropped.
    epoch: u64,
    /// The window that asked, to own the Windows prompt.
    owner: Option<isize>,
}

impl State {
    fn changing(&self) -> bool {
        matches!(self.step, FpsStep::Changing(_))
    }

    fn access(&self) -> Option<FpsAccess> {
        if self.unreadable && !self.changing() {
            return Some(FpsAccess::Blocked);
        }
        let known = self
            .membership
            .or_else(|| self.changing().then(Membership::default));
        known.map(|membership| FpsAccess::derive(membership, self.added, self.step))
    }
}

struct Inner {
    api: Arc<dyn AccessApi>,
    post: Post,
    state: RefCell<State>,
    save: RefCell<Option<Save>>,
    page: RefCell<Option<Listener>>,
    listeners: RefCell<Vec<Listener>>,
}

/// A handle; clones share one state. Lives on the UI thread.
#[derive(Clone)]
pub struct Fps(Rc<Inner>);

impl Default for Fps {
    /// Windows, or the fake of a test run; answers come back through the event loop.
    fn default() -> Self {
        worker::on_event_loop(source::from_environment())
    }
}

impl Fps {
    /// `post` is called on a worker thread and must bring the answer to [`Self::deliver`].
    pub fn new(api: Arc<dyn AccessApi>, post: Post) -> Self {
        Self(Rc::new(Inner {
            api,
            post,
            state: RefCell::default(),
            save: RefCell::default(),
            page: RefCell::default(),
            listeners: RefCell::default(),
        }))
    }

    pub fn snapshot(&self) -> FpsSnapshot {
        let state = self.0.state.borrow();
        let access = state.access();
        // Blocked offers a removal only when it was a capture that Windows denied
        let other_block =
            access == Some(FpsAccess::Blocked) && state.step != FpsStep::CaptureDenied;
        FpsSnapshot {
            access,
            capture: state.capture,
            added_by_app: state.added && !other_block,
            usable: state
                .membership
                .is_some_and(|membership| may_capture(membership, state.added, state.step)),
            problem: state
                .problem
                .or_else(|| (state.unreadable && !state.changing()).then_some(Problem::Unread)),
        }
    }

    /// Without this, or when it says no, nothing is added.
    pub fn set_saver(&self, save: impl Fn(bool) -> bool + 'static) {
        *self.0.save.borrow_mut() = Some(Rc::new(save));
    }

    /// The settings page's listener; a new window replaces it.
    pub fn show_on(&self, listener: impl Fn(FpsSnapshot) + 'static) {
        *self.0.page.borrow_mut() = Some(Rc::new(listener));
    }

    /// Told about every change of the snapshot, for as long as this lives.
    pub fn subscribe(&self, listener: impl Fn(FpsSnapshot) + 'static) {
        self.0.listeners.borrow_mut().push(Rc::new(listener));
    }

    /// The persisted flag as the settings have it.
    pub fn stored(&self, added_by_app: bool) {
        self.0.state.borrow_mut().added = added_by_app;
    }

    /// Reads Windows again, as when the page is opened: a refused or failed removal and a
    /// local failure are not said any longer. During a change the change reports.
    pub fn check(&self) {
        self.update(|state| {
            if matches!(
                state.step,
                FpsStep::Cancelled(AccessChange::Remove) | FpsStep::Failed(AccessChange::Remove)
            ) {
                state.step = FpsStep::Nothing;
            }
            state.problem = None;
        });
        let epoch = {
            let state = self.0.state.borrow();
            if state.changing() {
                return;
            }
            state.epoch
        };
        self.read(epoch);
    }

    pub fn turn_on(&self, owner: Option<isize>) {
        self.request(AccessChange::Add, owner);
    }

    pub fn remove(&self, owner: Option<isize>) {
        self.request(AccessChange::Remove, owner);
    }

    /// Repeats the last requested change. A denied capture or a failed read needs no prompt:
    /// it only looks again.
    pub fn try_again(&self, owner: Option<isize>) {
        let last = {
            let state = self.0.state.borrow();
            let only_look = state.unreadable || state.step == FpsStep::CaptureDenied;
            state.last.filter(|_| !only_look)
        };
        match last {
            Some(change) => self.request(change, owner),
            None => {
                self.update(|state| {
                    if !state.changing() {
                        state.step = FpsStep::Nothing;
                        state.unreadable = false;
                    }
                });
                self.check();
            }
        }
    }

    pub fn set_capture(&self, capture: Option<CaptureStatus>) {
        self.update(|state| state.capture = capture);
    }

    /// Starting the trace was denied.
    pub fn capture_denied(&self) {
        self.update(|state| {
            if !state.changing() {
                state.step = FpsStep::CaptureDenied;
                state.capture = None;
            }
        });
    }

    /// On the UI thread: what a worker found.
    pub fn deliver(&self, reply: Reply) {
        match reply.0 {
            Answer::Read { epoch, membership } => self.read_done(epoch, membership),
            Answer::BeforeAdd { membership } => self.add(membership),
            Answer::Changed {
                change,
                outcome,
                membership,
            } => self.changed(change, outcome, membership),
        }
    }

    fn request(&self, change: AccessChange, owner: Option<isize>) {
        if self.0.state.borrow().changing() {
            return;
        }
        self.update(|state| {
            state.step = FpsStep::Changing(change);
            state.last = Some(change);
            state.owner = owner;
            state.unreadable = false;
            state.problem = None;
            state.epoch += 1;
        });
        match change {
            // the flag is saved from a fresh read before anything is added
            AccessChange::Add => self.run(
                |api| Answer::BeforeAdd {
                    membership: api.read(),
                },
                Answer::BeforeAdd { membership: None },
            ),
            AccessChange::Remove => self.launch(change),
        }
    }

    fn read(&self, epoch: u64) {
        self.run(
            move |api| Answer::Read {
                epoch,
                membership: api.read(),
            },
            Answer::Read {
                epoch,
                membership: None,
            },
        );
    }

    fn launch(&self, change: AccessChange) {
        let owner = self.0.state.borrow().owner;
        let failed = Answer::Changed {
            change,
            outcome: Outcome::Failed,
            membership: None,
        };
        self.run(
            move |api| {
                let outcome = api.change(change, owner);
                Answer::Changed {
                    change,
                    outcome,
                    membership: api.read(),
                }
            },
            failed,
        );
    }

    /// `failed` is the answer if the job cannot run or panics.
    fn run(&self, job: impl FnOnce(&dyn AccessApi) -> Answer + Send + 'static, failed: Answer) {
        if let Err(reply) = worker::spawn(self.0.api.clone(), self.0.post.clone(), job, failed) {
            self.deliver(reply);
        }
    }

    /// The fresh read before an add: the flag is saved first, then the add is launched.
    fn add(&self, membership: Option<Membership>) {
        let Some(membership) = membership else {
            self.fail(Problem::Unread);
            return;
        };
        self.0.state.borrow_mut().membership = Some(membership);
        // nothing to add, so no prompt: the page shows what Windows says
        if membership.in_group || !membership.supported {
            self.end(FpsStep::Nothing);
            return;
        }
        let previous = self.0.state.borrow().added;
        if self.save(added_by_app_before_add(membership, previous)) {
            self.launch(AccessChange::Add);
        } else {
            self.0.state.borrow_mut().added = previous;
            self.fail(Problem::NotSaved);
        }
    }

    /// Ends a change on a failure of this PC, before Windows was asked.
    fn fail(&self, problem: Problem) {
        self.update(|state| {
            state.step = FpsStep::Nothing;
            state.problem = Some(problem);
            state.epoch += 1;
        });
    }

    /// Ends a change that never reached Windows.
    fn end(&self, step: FpsStep) {
        self.update(|state| {
            state.step = step;
            state.epoch += 1;
        });
    }

    /// `membership` was read after the change ended.
    fn changed(&self, change: AccessChange, outcome: Outcome, membership: Option<Membership>) {
        self.update(|state| {
            state.epoch += 1;
            state.step = match outcome {
                Outcome::Done => FpsStep::Changed(change),
                Outcome::Cancelled => FpsStep::Cancelled(change),
                Outcome::Failed => FpsStep::Failed(change),
            };
            match membership {
                Some(membership) => state.membership = Some(membership),
                // made and read back by `change`, only the second read failed
                None if outcome == Outcome::Done => {
                    if let Some(known) = &mut state.membership {
                        known.in_group = change == AccessChange::Add;
                    }
                }
                None => {}
            }
        });
        if let Some(membership) = membership {
            self.keep_flag(membership);
        }
    }

    /// A read asked for while no change ran; one that a change overtook is dropped, so the
    /// flag's rule never sees a membership that is about to change.
    fn read_done(&self, epoch: u64, membership: Option<Membership>) {
        if epoch != self.0.state.borrow().epoch || self.0.state.borrow().changing() {
            return;
        }
        self.update(|state| match membership {
            Some(membership) => {
                state.membership = Some(membership);
                state.unreadable = false;
            }
            None => state.unreadable = state.membership.is_none(),
        });
        if let Some(membership) = membership {
            self.keep_flag(membership);
        }
    }

    /// Applies the flag's rule after a read and saves a change.
    fn keep_flag(&self, membership: Membership) {
        let previous = self.0.state.borrow().added;
        let flag = added_by_app_after_read(membership, previous);
        if flag != previous {
            // a failed save is shown by the app; the next read tries again
            let _ = self.save(flag);
            self.tell();
        }
    }

    /// Sets the flag here and on disk. No state is borrowed while the app saves, because it
    /// redraws the page, which reads it.
    fn save(&self, flag: bool) -> bool {
        self.0.state.borrow_mut().added = flag;
        let save = self.0.save.borrow().clone();
        save.is_some_and(|save| save(flag))
    }

    /// Changes the state and tells the listeners if what they see changed.
    fn update(&self, change: impl FnOnce(&mut State)) {
        let before = self.snapshot();
        change(&mut self.0.state.borrow_mut());
        if self.snapshot() != before {
            self.tell();
        }
    }

    fn tell(&self) {
        let snapshot = self.snapshot();
        let page = self.0.page.borrow().clone();
        let others = self.0.listeners.borrow().clone();
        for listener in page.into_iter().chain(others) {
            listener(snapshot);
        }
    }
}

#[cfg(test)]
mod tests;
