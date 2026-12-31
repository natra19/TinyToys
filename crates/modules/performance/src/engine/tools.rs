//! The file picker and the `performance-file-users` thread. Restart Manager blocks, so it has
//! a thread of its own, started with the first check.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use tt_win::file_dialog::{self, Dialog, Request};
use tt_win::process::Snapshot;
use tt_win::restart_manager::{self, FileUsersError};

use super::worker::Worker;
use super::{Reply, Report};
use crate::file_users::{Holder, matched};

type Check = (u64, PathBuf);

pub(super) struct FileTools {
    report: Report,
    worker: RefCell<Option<Worker<Check>>>,
    /// The picker that is up, to take it down with the window.
    dialog: RefCell<Option<Dialog>>,
}

impl FileTools {
    pub(super) fn new(report: Report) -> Self {
        Self {
            report,
            worker: RefCell::new(None),
            dialog: RefCell::new(None),
        }
    }

    /// One picker at a time.
    pub(super) fn choose(&self, owner: isize) {
        if self.dialog.borrow().is_some() {
            return;
        }
        let report = self.report.clone();
        let shown = file_dialog::open(owner, Request::default(), move |chosen| {
            let chosen = chosen.map_err(|error| {
                tracing::warn!(%error, "file picker failed");
            });
            report(Reply::FileChosen(chosen));
        });
        match shown {
            Ok(dialog) => *self.dialog.borrow_mut() = Some(dialog),
            Err(error) => {
                tracing::warn!(%error, "file picker not shown");
                (self.report)(Reply::FileChosen(Err(())));
            }
        }
    }

    /// The picker answered.
    pub(super) fn chosen(&self) {
        self.dialog.borrow_mut().take();
    }

    pub(super) fn check(&self, check: u64, path: PathBuf) {
        let mut worker = self.worker.borrow_mut();
        if worker.is_none() {
            let report = self.report.clone();
            let started = Worker::start("performance-file-users", move |orders, stopped| {
                run(orders, stopped, &report);
            });
            match started {
                Ok(started) => *worker = Some(started),
                Err(error) => {
                    tracing::error!(%error, "file users thread not started");
                    (self.report)(Reply::FileUsers(check, Err(FileUsersError::Windows(0))));
                    return;
                }
            }
        }
        if let Some(worker) = worker.as_ref() {
            worker.send((check, path));
        }
    }

    pub(super) fn stop(&self) {
        if let Some(dialog) = self.dialog.borrow_mut().take() {
            dialog.close();
        }
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.stop();
        }
    }
}

fn run(orders: Receiver<Check>, stopped: &AtomicBool, report: &Report) {
    while let Ok(mut order) = orders.recv() {
        // only the newest file is wanted
        while let Ok(newer) = orders.try_recv() {
            order = newer;
        }
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        let (check, path) = order;
        let result = holders(&path);
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        report(Reply::FileUsers(check, result));
    }
}

/// Who holds the file, checked against a snapshot of the processes taken now.
fn holders(path: &std::path::Path) -> Result<Vec<Holder>, FileUsersError> {
    let users = restart_manager::file_users(path)?;
    let processes = Snapshot::default().take_plain().map_err(|error| {
        tracing::warn!(%error, "no process snapshot");
        FileUsersError::Windows(0)
    })?;
    Ok(matched(users, &processes))
}

#[cfg(test)]
mod tests;
