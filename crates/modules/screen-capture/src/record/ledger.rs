//! The recovery list: the part files of recordings that are not finished. Only a file listed
//! here is ever touched. One path per line; no name is logged.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tt_win::record::video::Recovery;

/// Parts a recording of this process is writing: never recovered, whoever reads the list.
static LIVE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Held around every read and rewrite of a list.
static FILE: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn live(part: &Path) -> bool {
    lock(&LIVE).as_ref().is_some_and(|set| set.contains(part))
}

/// The list keeps at most this many, the newest.
const MOST: usize = 50;

/// Whether a line of the list can name a part file of a recording at all.
fn names_a_part(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    path.is_absolute() && name.is_some_and(|n| n.to_ascii_lowercase().ends_with(".mp4.part"))
}

/// Whether a line can name a half made file that is only ever thrown away.
fn names_a_scrap(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    path.is_absolute()
        && name.is_some_and(|n| {
            let n = n.to_ascii_lowercase();
            n.ends_with(".gif.part") || n.ends_with(".mp4.part")
        })
}

/// What recovering the list came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Recovered {
    pub kept: Vec<PathBuf>,
    pub unclear: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Ledger {
    file: PathBuf,
}

impl Ledger {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self { file }
    }

    /// A list that is not there is empty; one that cannot be read is an error.
    fn read(&self) -> io::Result<Vec<PathBuf>> {
        let text = match std::fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        Ok(text
            .lines()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
    }

    pub(crate) fn parts(&self) -> Vec<PathBuf> {
        self.read().unwrap_or_default()
    }

    /// `false` when the list could not be read and is left as it is.
    fn change(&self, edit: impl FnOnce(&mut Vec<PathBuf>)) -> bool {
        let _held = lock(&FILE);
        let mut parts = match self.read() {
            Ok(parts) => parts,
            Err(error) => {
                tracing::warn!(%error, "the recovery list was not read and is left as it is");
                return false;
            }
        };
        edit(&mut parts);
        if let Err(error) = self.write(&parts) {
            tracing::warn!(%error, "the recovery list was not written");
        }
        true
    }

    fn write(&self, parts: &[PathBuf]) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let text: String = parts
            .iter()
            .filter_map(|part| part.to_str())
            .map(|part| format!("{part}\n"))
            .collect();
        tt_win::atomic_file::write(
            &self.file,
            text.as_bytes(),
            tt_win::atomic_file::Existing::Replace,
        )
    }

    pub(crate) fn add(&self, part: &Path) {
        lock(&LIVE)
            .get_or_insert_default()
            .insert(part.to_path_buf());
        let listed = self.change(|parts| {
            parts.push(part.to_path_buf());
            parts.drain(..parts.len().saturating_sub(MOST));
        });
        if !listed {
            tracing::warn!("the new recording is not in the recovery list");
        }
    }

    /// The recording of `part` is over; `keep` when the part file is still to be recovered.
    pub(crate) fn done(&self, part: &Path, keep: bool) {
        if let Some(set) = lock(&LIVE).as_mut() {
            set.remove(part);
        }
        if !keep {
            self.change(|parts| parts.retain(|p| p != part));
        }
    }

    /// The writer of a part that is only ever thrown away is over. It is forgotten only
    /// when the file is surely gone: a drive that dropped out keeps it listed, for
    /// [`Self::sweep`] to remove later.
    pub(crate) fn forget_scrap(&self, part: &Path) {
        let gone =
            matches!(part.try_exists(), Ok(false)) && part.parent().is_some_and(Path::is_dir);
        self.done(part, !gone);
    }

    /// For the list of half made GIFs and trimmed copies: deletes what a crash left. Only a
    /// listed regular file is touched; an entry stays while its drive is not there.
    pub(crate) fn sweep(&self) {
        for part in self.parts() {
            if live(&part) {
                continue;
            }
            let done = !names_a_scrap(&part)
                || match std::fs::symlink_metadata(&part) {
                    Ok(entry) if entry.is_file() => std::fs::remove_file(&part).is_ok(),
                    Ok(_) => true,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        part.parent().is_some_and(Path::is_dir)
                    }
                    Err(_) => false,
                };
            if done {
                self.change(|parts| parts.retain(|p| p != &part));
            }
        }
    }

    /// Saves what interrupted recordings left. An entry stays when its file could not be
    /// read or its folder is not there, as on a drive that is not connected.
    pub(crate) fn recover(&self, recover: impl Fn(&Path) -> io::Result<Recovery>) -> Recovered {
        let mut found = Recovered::default();
        for part in self.parts() {
            if live(&part) {
                continue;
            }
            if self.take_up(&part, &recover, &mut found) {
                self.change(|parts| parts.retain(|p| p != &part));
            }
        }
        found
    }

    /// Whether the entry of `part` is done with. Only a regular file is handed on.
    fn take_up(
        &self,
        part: &Path,
        recover: impl Fn(&Path) -> io::Result<Recovery>,
        found: &mut Recovered,
    ) -> bool {
        if !names_a_part(part) {
            return true;
        }
        let folder_there = || part.parent().is_some_and(Path::is_dir);
        let outcome = match std::fs::symlink_metadata(part) {
            Ok(entry) if entry.is_file() => recover(part),
            // a link or a folder: not ours, and not touched
            Ok(_) => return true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return folder_there(),
            Err(error) => Err(error),
        };
        match outcome {
            Ok(Recovery::Kept(path)) => found.kept.push(path),
            Ok(Recovery::Unclear) => found.unclear = true,
            Ok(Recovery::Removed) => {}
            Ok(Recovery::Missing) => return folder_there(),
            Err(error) => {
                tracing::warn!(%error, "an interrupted recording was not read");
                return false;
            }
        }
        true
    }
}

/// Ties the list to one recording, whose part file is known only once it has started and which
/// may end before that.
#[derive(Clone)]
pub(crate) struct Entry {
    ledger: Ledger,
    state: Arc<Mutex<(Option<PathBuf>, Option<bool>)>>,
}

impl Entry {
    pub(crate) fn new(ledger: Ledger) -> Self {
        Self {
            ledger,
            state: Arc::default(),
        }
    }

    pub(crate) fn started(&self, part: &Path) {
        let mut state = lock(&self.state);
        state.0 = Some(part.to_path_buf());
        if state.1 != Some(false) {
            self.ledger.add(part);
            if let Some(keep) = state.1 {
                self.ledger.done(part, keep);
            }
        }
    }

    pub(crate) fn ended(&self, keep: bool) {
        let mut state = lock(&self.state);
        state.1 = Some(keep);
        if let Some(part) = &state.0 {
            self.ledger.done(part, keep);
        }
    }
}
