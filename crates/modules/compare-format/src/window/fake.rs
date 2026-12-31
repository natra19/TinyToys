//! A desktop that only records: no clipboard, dialog, focus or timer of the machine. Jobs and
//! replies wait until the test runs them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_win::file_dialog::Request;

use super::{Desktop, Job, Reply, Reporter, TimerKind};
use crate::ui::CompareWindow;

/// The wait and what runs after it.
type Armed = (Duration, Box<dyn FnOnce()>);

#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) jobs: RefCell<VecDeque<Job>>,
    pub(crate) replies: Arc<Mutex<Vec<Reply>>>,
    pub(crate) reads: RefCell<Vec<u64>>,
    pub(crate) copies: RefCell<Vec<String>>,
    pub(crate) opens: RefCell<Vec<(u64, Request)>>,
    pub(crate) saves: RefCell<Vec<(u64, Request)>>,
    pub(crate) focused: Cell<bool>,
    pub(crate) placed: Cell<Option<(u16, u16)>>,
    pub(crate) log: RefCell<Vec<String>>,
    timers: RefCell<HashMap<TimerKind, Armed>>,
}

impl Fake {
    pub(crate) fn armed(&self, timer: TimerKind) -> Option<Duration> {
        self.timers.borrow().get(&timer).map(|(after, _)| *after)
    }

    pub(crate) fn fire(&self, timer: TimerKind) {
        let (_, run) = self
            .timers
            .borrow_mut()
            .remove(&timer)
            .expect("a timer is armed");
        run();
    }

    /// Runs the queued jobs; their replies wait in `replies`.
    pub(crate) fn run_jobs(&self) {
        loop {
            let job = self.jobs.borrow_mut().pop_front();
            let Some(job) = job else { return };
            job();
        }
    }

    fn note(&self, what: &str) {
        self.log.borrow_mut().push(what.to_owned());
    }
}

impl Desktop for Fake {
    fn run(&self, job: Job) {
        self.jobs.borrow_mut().push_back(job);
    }

    fn reporter(&self) -> Reporter {
        let replies = self.replies.clone();
        Arc::new(move |reply| replies.lock().expect("replies").push(reply))
    }

    fn read_clipboard(&self, token: u64) {
        self.reads.borrow_mut().push(token);
    }

    fn copy(&self, text: String) {
        self.copies.borrow_mut().push(text);
    }

    fn open_file(&self, token: u64, request: Request, _: &slint::Window) {
        self.opens.borrow_mut().push((token, request));
    }

    fn save_file(&self, token: u64, request: Request, _: &slint::Window) {
        self.saves.borrow_mut().push((token, request));
    }

    fn close_dialogs(&self) {
        self.note("close-dialogs");
    }

    fn remember_focus(&self) {
        self.note("remember");
    }

    fn return_focus(&self) {
        self.note("return");
    }

    fn has_keyboard(&self, _: &slint::Window) -> bool {
        self.focused.get()
    }

    fn activate(&self, _: &slint::Window) {
        self.note("activate");
        self.focused.set(true);
    }

    fn present(&self, _: &CompareWindow, size: (u16, u16), _: bool) {
        self.note(&format!("present {}x{}", size.0, size.1));
    }

    fn placed(&self) -> Option<(u16, u16)> {
        self.placed.get()
    }

    fn save(&self, job: Job) {
        self.run(job);
    }

    fn retheme(&self, _: &CompareWindow, _: bool) {
        self.note("retheme");
    }

    fn arm(&self, timer: TimerKind, after: Duration, fire: Box<dyn FnOnce()>) {
        self.timers.borrow_mut().insert(timer, (after, fire));
    }

    fn disarm(&self, timer: TimerKind) {
        self.timers.borrow_mut().remove(&timer);
    }
}
