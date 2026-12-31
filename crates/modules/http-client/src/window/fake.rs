//! A desktop that only records: no clipboard, dialog, focus or timer of the machine. Jobs and
//! replies wait until the test runs them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_http::store::{RecycleBin, Recycled};
use tt_win::file_dialog::Request;

use super::desktop::{Certificates, Desktop, Reply, Reporter, SaveTo, TimerKind};
use crate::jobs::fake::Script;
use crate::jobs::lane::Job;
use crate::jobs::transport::Transport;
use crate::ui::HttpWindow;

#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) jobs: RefCell<VecDeque<Job>>,
    /// Jobs of the thread beside the one for views.
    pub(crate) previews: RefCell<VecDeque<Job>>,
    /// Requests wait here: a test decides when they are answered.
    pub(crate) requests: RefCell<VecDeque<Job>>,
    pub(crate) replies: Arc<Mutex<Vec<Reply>>>,
    pub(crate) reads: RefCell<Vec<u64>>,
    /// Text and whether it was kept out of clipboard history.
    pub(crate) copies: RefCell<Vec<(String, bool)>>,
    pub(crate) saves: RefCell<Vec<(u64, Request)>>,
    pub(crate) saved: Arc<Mutex<Vec<u8>>>,
    pub(crate) log: RefCell<Vec<String>>,
    pub(crate) focused: Cell<bool>,
    pub(crate) script: Arc<Script>,
    /// Folder and file dialogs asked for, by token.
    pub(crate) picks: RefCell<Vec<u64>>,
    pub(crate) documents: RefCell<Option<PathBuf>>,
    pub(crate) bin: Arc<FakeBin>,
    /// Pages the browser was asked to open.
    pub(crate) opened: RefCell<Vec<String>>,
    pub(crate) certificates: RefCell<Vec<tt_win::cert_store::ClientCertificate>>,
    timers: RefCell<HashMap<TimerKind, Box<dyn FnOnce()>>>,
}

/// Removes what it is given, unless `refuse` says the drive has no bin.
#[derive(Default)]
pub(crate) struct FakeBin {
    pub(crate) refuse: std::sync::atomic::AtomicBool,
    pub(crate) recycled: Mutex<Vec<PathBuf>>,
}

impl RecycleBin for FakeBin {
    fn recycle(&self, path: &Path) -> io::Result<Recycled> {
        if self.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(Recycled::NotPossible);
        }
        if path.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
        self.recycled.lock().expect("bin").push(path.to_owned());
        Ok(Recycled::Recycled)
    }
}

/// A save dialog's choice that keeps the bytes.
pub(crate) struct Kept(pub(crate) Arc<Mutex<Vec<u8>>>);

impl SaveTo for Kept {
    fn path(&self) -> &Path {
        Path::new("kept")
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        bytes.clone_into(&mut self.0.lock().expect("saved"));
        Ok(())
    }
}

impl Fake {
    pub(crate) fn run_jobs(&self) {
        loop {
            let job = self.jobs.borrow_mut().pop_front();
            let job = job.or_else(|| self.previews.borrow_mut().pop_front());
            let Some(job) = job else { return };
            job();
        }
    }

    pub(crate) fn run_requests(&self) {
        loop {
            let job = self.requests.borrow_mut().pop_front();
            let Some(job) = job else { return };
            job();
        }
    }

    pub(crate) fn armed(&self, timer: TimerKind) -> bool {
        self.timers.borrow().contains_key(&timer)
    }

    pub(crate) fn fire(&self, timer: TimerKind) {
        let run = self.timers.borrow_mut().remove(&timer);
        run.expect("a timer is armed")();
    }

    fn note(&self, what: &str) {
        self.log.borrow_mut().push(what.to_owned());
    }
}

impl Desktop for Fake {
    fn run(&self, job: Job) {
        self.jobs.borrow_mut().push_back(job);
    }

    fn aside(&self, job: Job) {
        self.previews.borrow_mut().push_back(job);
    }

    fn disk(&self, job: Job) {
        self.jobs.borrow_mut().push_back(job);
    }

    fn request(&self, job: Job) {
        self.requests.borrow_mut().push_back(job);
    }

    fn join_requests(&self) {
        self.note("join");
    }

    fn transport(&self) -> Arc<dyn Transport> {
        self.script.clone()
    }

    fn reporter(&self) -> Reporter {
        let replies = self.replies.clone();
        Arc::new(move |reply| replies.lock().expect("replies").push(reply))
    }

    fn read_clipboard(&self, token: u64) {
        self.reads.borrow_mut().push(token);
    }

    fn copy(&self, text: String, private: bool) {
        self.copies.borrow_mut().push((text, private));
    }

    fn save_file(&self, token: u64, request: Request, _: &slint::Window) {
        self.saves.borrow_mut().push((token, request));
    }

    fn choose_file(&self, token: u64, _: Request, _: &slint::Window) {
        self.picks.borrow_mut().push(token);
    }

    fn choose_folder(&self, token: u64, _: &slint::Window) {
        self.picks.borrow_mut().push(token);
    }

    fn documents(&self) -> Option<PathBuf> {
        self.documents.borrow().clone()
    }

    fn bin(&self) -> Arc<dyn RecycleBin + Send + Sync> {
        self.bin.clone()
    }

    fn open_url(&self, url: String) {
        self.opened.borrow_mut().push(url);
    }

    fn certificates(&self) -> Certificates {
        let listed = self.certificates.borrow().clone();
        Box::new(move || Ok(listed))
    }

    fn reveal(&self, _: PathBuf) {
        self.note("reveal");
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

    fn present(&self, _: &HttpWindow, size: (u16, u16), _: bool) {
        self.note(&format!("present {}x{}", size.0, size.1));
    }

    fn placed(&self) -> Option<(u16, u16)> {
        None
    }

    fn retheme(&self, _: &HttpWindow, _: bool) {
        self.note("retheme");
    }

    fn arm(&self, timer: TimerKind, _: Duration, fire: Box<dyn FnOnce()>) {
        self.timers.borrow_mut().insert(timer, fire);
    }

    fn disarm(&self, timer: TimerKind) {
        self.timers.borrow_mut().remove(&timer);
    }
}
