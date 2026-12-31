//! Local data: state, secrets, cookies, tabs and history, under one folder of this PC
//! (`%LOCALAPPDATA%\TinyToys\http`). Every file is written atomically.

pub mod history;
mod paths;
pub mod secrets;
pub mod state;
pub mod tabs;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use super::files::disk;

pub use history::{HistoryEntry, Sent};
pub use paths::{LocalData, PathData};
pub use secrets::{
    OriginDecision, SHARED_PREFIX, SecretName, Secrets, SharedEnvironment, SharedVariable, Source,
    is_shared,
};
pub use state::{CollectionState, InvalidProxy, LocalProxy, RequestLocal, State};
pub use tabs::{Tab, Tabs};

/// Encryption for the current Windows user: `tt_win::dpapi`, or a fake.
pub trait Protector {
    fn protect(&self, plain: &[u8]) -> io::Result<Vec<u8>>;
    fn unprotect(&self, protected: &[u8]) -> io::Result<Vec<u8>>;
}

/// What the user is to be told about a local file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// It could not be understood and was renamed to `<name>.bad`.
    MovedAside(&'static str),
    /// `Couldn't read your saved secrets. They are left as they are.`
    SecretsUnreadable,
    /// It could not be read now; it is left alone and not written again.
    Unavailable(&'static str),
}

pub struct Loaded<T> {
    pub value: T,
    pub notice: Option<Notice>,
}

/// The value may be cookies.
impl<T> std::fmt::Debug for Loaded<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Loaded(.., {:?})", self.notice)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    /// The file on disk could not be read, so it is not overwritten.
    #[error("Couldn't read your saved data. It is left as it is.")]
    Blocked,
    #[error("Couldn't save the file.")]
    Io(io::ErrorKind),
}

impl From<io::Error> for LocalError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

const MAX_LOCAL: u64 = 256 * 1024 * 1024;
const STATE: &str = "state.toml";
const SECRETS: &str = "secrets.bin";
const COOKIES: &str = "cookies.bin";
const TABS: &str = "tabs.bin";
/// The tabs that could not be restored, kept beside the list they were in.
const REFUSED_TABS: &str = "tabs-refused.bin";

pub struct LocalStore<P> {
    folder: PathBuf,
    protector: P,
    /// Files that could not be read and must not be written over.
    blocked: Mutex<BTreeSet<&'static str>>,
}

impl<P: Protector> LocalStore<P> {
    /// Nothing is created until something is saved.
    pub fn new(folder: PathBuf, protector: P) -> Self {
        Self {
            folder,
            protector,
            blocked: Mutex::default(),
        }
    }

    /// Where large responses go.
    pub fn tmp_dir(&self) -> PathBuf {
        self.folder.join("tmp")
    }

    fn is_blocked(&self, name: &'static str) -> bool {
        self.blocked.lock().map_or(true, |set| set.contains(name))
    }

    fn block(&self, name: &'static str) {
        if let Ok(mut set) = self.blocked.lock() {
            set.insert(name);
        }
    }

    fn write(&self, name: &'static str, bytes: &[u8]) -> Result<(), LocalError> {
        if self.is_blocked(name) {
            return Err(LocalError::Blocked);
        }
        fs::create_dir_all(&self.folder)?;
        disk::write(&self.folder.join(name), bytes, disk::Existing::Replace)?;
        Ok(())
    }

    fn write_protected(&self, name: &'static str, plain: &[u8]) -> Result<(), LocalError> {
        let protected = self.protector.protect(plain)?;
        self.write(name, &protected)
    }

    /// `Ok(None)` if there is no file.
    fn read_raw(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match disk::read_up_to(&self.folder.join(name), MAX_LOCAL) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// To `<name>.bad`, `.bad-2`…: what was kept aside before stays.
    fn move_aside(&self, name: &'static str) -> Notice {
        let from = self.folder.join(name);
        for number in 1..1000 {
            let to = self.folder.join(match number {
                1 => format!("{name}.bad"),
                _ => format!("{name}.bad-{number}"),
            });
            // A hard link never replaces.
            match fs::hard_link(&from, &to) {
                Ok(()) if fs::remove_file(&from).is_ok() => return Notice::MovedAside(name),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                _ => break,
            }
        }
        self.block(name);
        Notice::Unavailable(name)
    }

    /// Reads and decodes a file. One that can't be understood is moved aside.
    fn load<T: Default>(
        &self,
        name: &'static str,
        encrypted: bool,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Loaded<T> {
        let found = match self.read_raw(name) {
            Ok(found) => found,
            Err(_) => {
                self.block(name);
                return Loaded {
                    value: T::default(),
                    notice: Some(Notice::Unavailable(name)),
                };
            }
        };
        let value = match found {
            None => Some(T::default()),
            Some(bytes) if encrypted => self
                .protector
                .unprotect(&bytes)
                .ok()
                .and_then(|plain| decode(&plain)),
            Some(bytes) => decode(&bytes),
        };
        match value {
            Some(value) => Loaded {
                value,
                notice: None,
            },
            None => Loaded {
                value: T::default(),
                notice: Some(self.move_aside(name)),
            },
        }
    }

    /// An unreadable `secrets.bin` stays where it is and is not written again.
    pub fn load_secrets(&self) -> Loaded<Secrets> {
        let secrets = match self.read_raw(SECRETS) {
            Ok(None) => Some(Secrets::default()),
            Ok(Some(bytes)) => self
                .protector
                .unprotect(&bytes)
                .ok()
                .and_then(|plain| Secrets::decode(&plain)),
            Err(_) => None,
        };
        match secrets {
            Some(value) => Loaded {
                value,
                notice: None,
            },
            None => {
                self.block(SECRETS);
                Loaded {
                    value: Secrets::default(),
                    notice: Some(Notice::SecretsUnreadable),
                }
            }
        }
    }

    pub fn save_secrets(&self, secrets: &Secrets) -> Result<(), LocalError> {
        self.write_protected(SECRETS, &secrets.encode()?)
    }

    /// The jars as their owner wrote them; empty if there are none.
    pub fn load_cookies(&self) -> Loaded<Vec<u8>> {
        self.load(COOKIES, true, |plain| Some(plain.to_vec()))
    }

    pub fn save_cookies(&self, jars: &[u8]) -> Result<(), LocalError> {
        self.write_protected(COOKIES, jars)
    }

    pub fn load_state(&self) -> Loaded<State> {
        self.load(STATE, false, State::decode)
    }

    pub fn save_state(&self, state: &State) -> Result<(), LocalError> {
        self.write(STATE, state.encode()?.as_bytes())
    }

    pub fn load_tabs(&self) -> Loaded<Tabs> {
        self.load(TABS, true, Tabs::decode)
    }

    pub fn save_tabs(&self, tabs: &Tabs) -> Result<(), LocalError> {
        self.write_protected(TABS, &tabs.encode()?)
    }

    pub fn load_refused_tabs(&self) -> Loaded<Tabs> {
        self.load(REFUSED_TABS, true, Tabs::decode)
    }

    pub fn save_refused_tabs(&self, tabs: &Tabs) -> Result<(), LocalError> {
        self.write_protected(REFUSED_TABS, &tabs.encode()?)
    }

    pub fn refused_tabs_path(&self) -> PathBuf {
        self.folder.join(REFUSED_TABS)
    }
}

impl<P> std::fmt::Debug for LocalStore<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LocalStore(..)")
    }
}
