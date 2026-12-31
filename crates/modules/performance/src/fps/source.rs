//! Where the membership comes from: Windows, or the fake of an end-to-end test run.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tt_core::perf::fps::{AccessChange, Membership};
use tt_win::fps_access::{self, Outcome};

const DATA_DIR_VARIABLE: &str = "TINYTOYS_DATA_DIR";
const FAKE_VARIABLE: &str = "TINYTOYS_FAKE_ACCESS";
/// How long a fake change stays `Waiting`, so that a test can see it.
const FAKE_WAIT: Duration = Duration::from_secs(1);

/// Both calls block: they are made on worker threads.
pub trait AccessApi: Send + Sync {
    /// `None` if Windows could not be read.
    fn read(&self) -> Option<Membership>;
    fn change(&self, change: AccessChange, owner: Option<isize>) -> Outcome;
}

struct Windows;

impl AccessApi for Windows {
    fn read(&self) -> Option<Membership> {
        fps_access::read()
            .inspect_err(|error| tracing::warn!(%error, "group membership not read"))
            .ok()
    }

    fn change(&self, change: AccessChange, owner: Option<isize>) -> Outcome {
        fps_access::change(change, owner)
    }
}

/// Never starts a process. Each change takes the next outcome of the list; after the last
/// one, every change is cancelled.
struct Fake {
    state: Mutex<(Membership, VecDeque<Outcome>)>,
    wait: Duration,
}

impl Fake {
    /// `value` is a membership (`off`, `member`, `active`, `leftover`, `unsupported`) followed
    /// by outcomes (`done`, `cancelled`, `failed`), separated by commas. A word that is not
    /// known means `off` or `cancelled`: never Windows.
    fn new(value: &str, wait: Duration) -> Self {
        let mut words = value.split(',').map(str::trim);
        let (in_group, in_token, supported) = match words.next() {
            Some("member") => (true, false, true),
            Some("active") => (true, true, true),
            Some("leftover") => (false, true, true),
            Some("unsupported") => (false, false, false),
            _ => (false, false, true),
        };
        let outcomes = words
            .map(|word| match word {
                "done" => Outcome::Done,
                "failed" => Outcome::Failed,
                _ => Outcome::Cancelled,
            })
            .collect();
        let membership = Membership {
            in_group,
            in_token,
            supported,
        };
        Self {
            state: Mutex::new((membership, outcomes)),
            wait,
        }
    }
}

impl AccessApi for Fake {
    fn read(&self) -> Option<Membership> {
        Some(self.state.lock().unwrap_or_else(PoisonError::into_inner).0)
    }

    fn change(&self, change: AccessChange, _owner: Option<isize>) -> Outcome {
        std::thread::sleep(self.wait);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let outcome = state.1.pop_front().unwrap_or(Outcome::Cancelled);
        if outcome == Outcome::Done {
            // as in Windows, the token changes only at the next sign-in
            state.0.in_group = change == AccessChange::Add;
        }
        outcome
    }
}

/// The fake's list, only for a run with its own data folder.
fn fake_value(data_dir: Option<OsString>, fake: Option<OsString>) -> Option<String> {
    data_dir.filter(|folder| !folder.is_empty())?;
    Some(fake?.to_string_lossy().into_owned())
}

pub(super) fn from_environment() -> Arc<dyn AccessApi> {
    let value = fake_value(
        std::env::var_os(DATA_DIR_VARIABLE),
        std::env::var_os(FAKE_VARIABLE),
    );
    match value {
        Some(value) => {
            // the end-to-end test looks for this line before it presses a button
            tracing::info!("fake FPS access in use");
            Arc::new(Fake::new(&value, FAKE_WAIT))
        }
        None => Arc::new(Windows),
    }
}

#[cfg(test)]
mod tests;
