//! What the Import dialog and the report hold.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::transfer::report::Shown;
use crate::transfer::source::Kind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Reading,
    Writing,
    Cancelling,
}

/// Tells the worker to stop; also when the dialog goes away, with the window or otherwise.
#[derive(Default)]
pub(crate) struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub(super) fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }

    pub(super) fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Drop for Cancel {
    fn drop(&mut self) {
        self.set();
    }
}

#[derive(Default)]
pub(crate) struct ImportForm {
    /// Tells this dialog's answers from those of an earlier one.
    pub(crate) number: u64,
    pub(crate) kind: Kind,
    pub(crate) command: String,
    /// What the command would leave out.
    pub(crate) command_note: String,
    pub(crate) file: Option<PathBuf>,
    pub(crate) folder: Option<PathBuf>,
    pub(crate) environments_only: bool,
    /// 0 a new collection, else an open one of `open`.
    pub(crate) into: usize,
    pub(crate) open: Vec<(PathBuf, String)>,
    /// Where a new collection folder is made.
    pub(crate) parent: Option<PathBuf>,
    pub(crate) phase: Phase,
    pub(crate) cancel: Cancel,
    pub(crate) error: String,
}

impl ImportForm {
    pub(crate) fn source(&self) -> Option<&Path> {
        if self.kind.is_folder() {
            self.folder.as_deref()
        } else {
            self.file.as_deref()
        }
    }

    /// An open collection the environments would go into.
    pub(crate) fn existing(&self) -> Option<&Path> {
        if !self.environments_only || self.kind.is_folder() || self.kind == Kind::Curl {
            return None;
        }
        self.open
            .get(self.into.checked_sub(1)?)
            .map(|(root, _)| root.as_path())
    }

    pub(crate) fn ready(&self) -> bool {
        self.phase == Phase::Idle
            && match self.kind {
                Kind::Curl => !self.command.trim().is_empty(),
                _ => {
                    self.source().is_some() && (self.existing().is_some() || self.parent.is_some())
                }
            }
    }
}

pub(crate) struct ReportForm {
    pub(crate) shown: Shown,
    /// The collection `Open collection` opens.
    pub(crate) root: PathBuf,
}
