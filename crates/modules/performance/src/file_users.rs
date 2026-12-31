//! "Who is using this file": what the panel holds. The path is never logged or saved.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tt_core::perf::{AppKind, FileUser, ProcessRecord};
use tt_win::restart_manager::FileUsersError;

pub(crate) const CHECKING: &str = "Checking...";
pub(crate) const NOTHING: &str = "No app using this file was found.";
pub(crate) const INCOMPLETE: &str = "The list may be incomplete. Processes Windows protects and \
                                     some ways of holding a file are not reported.";
pub(crate) const FOLDER: &str = "Folders aren't supported. Choose a file.";
pub(crate) const MISSING_FILE: &str = "That file no longer exists.";
pub(crate) const ONLY_FIRST: &str = "Only the first file is checked.";
pub(crate) const PICKER_FAILED: &str = "Couldn't open the file picker.";

/// A process that was found in the snapshot taken with the answer.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Holder {
    pub(crate) user: FileUser,
    /// The image name, for a user Windows gives no name.
    pub(crate) image: String,
}

impl Holder {
    pub(crate) fn name(&self) -> &str {
        match self.user.name.trim() {
            "" => &self.image,
            name => name,
        }
    }

    /// `PID 812 · Critical`.
    pub(crate) fn detail(&self) -> String {
        let kind = match &self.user.kind {
            AppKind::App => "App".to_owned(),
            AppKind::Service(short) => format!("Service {short}"),
            AppKind::Explorer => "Windows Explorer".to_owned(),
            AppKind::Console => "Console".to_owned(),
            AppKind::Critical => "Critical".to_owned(),
            AppKind::Unknown => "Unknown".to_owned(),
        };
        format!("PID {} · {kind}", self.user.identity.pid)
    }
}

/// Keeps the users whose PID and start time are a process of `processes`.
pub(crate) fn matched(users: Vec<FileUser>, processes: &[ProcessRecord]) -> Vec<Holder> {
    users
        .into_iter()
        .filter_map(|user| {
            let record = processes.iter().find(|p| p.identity == user.identity)?;
            Some(Holder {
                image: record.name.clone(),
                user,
            })
        })
        .collect()
}

#[derive(Clone)]
pub(crate) enum State {
    Checking,
    Done(Vec<Holder>),
    Failed(FileUsersError),
}

/// The open panel.
pub(crate) struct Panel {
    /// The check whose answer is waited for or shown.
    pub(crate) check: u64,
    pub(crate) path: PathBuf,
    pub(crate) state: State,
}

/// Unique for the whole process, so that the answer of a closed or replaced check, also one of
/// an earlier window, matches nothing.
fn next_check() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Panel {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            check: next_check(),
            path,
            state: State::Checking,
        }
    }

    /// Returns whether the answer was for this check.
    pub(crate) fn answered(
        &mut self,
        check: u64,
        result: Result<Vec<Holder>, FileUsersError>,
    ) -> bool {
        if check != self.check {
            return false;
        }
        self.state = match result {
            Ok(holders) => State::Done(holders),
            Err(error) => State::Failed(error),
        };
        true
    }

    /// The text in place of, or above, the results; nothing when there are results.
    pub(crate) fn message(&self) -> String {
        match &self.state {
            State::Checking => CHECKING.to_owned(),
            State::Done(holders) if holders.is_empty() => NOTHING.to_owned(),
            State::Done(_) => String::new(),
            State::Failed(FileUsersError::Folder) => FOLDER.to_owned(),
            State::Failed(FileUsersError::Missing) => MISSING_FILE.to_owned(),
            State::Failed(FileUsersError::Windows(code)) => {
                format!("Couldn't check this file. (error {code})")
            }
        }
    }

    pub(crate) fn holders(&self) -> &[Holder] {
        match &self.state {
            State::Done(holders) => holders,
            _ => &[],
        }
    }

    /// Whether the note about an incomplete list is shown.
    pub(crate) fn noted(&self) -> bool {
        matches!(self.state, State::Done(_))
    }

    pub(crate) fn can_check_again(&self) -> bool {
        !matches!(
            self.state,
            State::Checking | State::Failed(FileUsersError::Folder)
        )
    }
}

#[cfg(test)]
mod tests;
