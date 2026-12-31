//! Membership of Performance Log Users, which event tracing for FPS needs.
//!
//! Reading needs no rights. Changing runs Windows' own `net.exe` once, elevated by the user's
//! consent. Account names and SIDs are never logged or put in errors.

mod command;
mod launch;
mod query;
mod redirect;

pub use tt_core::perf::fps::{AccessChange, Membership};

use launch::{Elevator, LaunchError, ShellElevator};

use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use crate::OsError;

#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    #[error("could not read the group membership: {0}")]
    Os(#[from] OsError),
    /// The status of a NetManagement call.
    #[error("could not list the group (status {0})")]
    Group(u32),
}

/// How a change ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Made, and read back from Windows.
    Done,
    /// The user did not allow the prompt; nothing was changed.
    Cancelled,
    Failed,
}

/// The state of this process's own account, also when another account approves prompts.
pub fn read() -> Result<Membership, AccessError> {
    let group = query::Sid::performance_log_users()?;
    Ok(Membership {
        in_group: query::is_direct_member(&group)?,
        in_token: query::is_in_token(&group)?,
        supported: supported(query::request()?.supported, crate::package::has_identity()),
    })
}

/// Adds or removes this process's account. Shows one Windows prompt and blocks until the
/// user has answered and the change is made: call it on a worker thread. The prompt opens
/// in front of `owner`, a window handle, if one is given.
///
/// Returns `Failed` without starting anything for an unsupported account, in an MSIX package,
/// or if this user's registry redirects how programs are run elevated.
pub fn change(change: AccessChange, owner: Option<isize>) -> Outcome {
    let mut request = match query::request() {
        Ok(request) => request,
        Err(error) => {
            tracing::warn!(%error, "could not prepare the group change");
            return Outcome::Failed;
        }
    };
    request.supported = supported(request.supported, crate::package::has_identity());
    request.redirected = redirect::is_present(HKEY_CURRENT_USER);
    request.owner = owner;
    apply(change, &request, &ShellElevator, || {
        read().map(|membership| membership.in_group)
    })
}

/// Whether a per-user registry key overrides elevated `.exe` launches (`HKCU\Software\Classes`).
pub(crate) fn is_runas_redirected() -> bool {
    redirect::is_present(HKEY_CURRENT_USER)
}

/// The Store does not accept an app that elevates, so a packaged app changes no account.
fn supported(account: bool, packaged: bool) -> bool {
    account && !packaged
}

/// What `net.exe` is told: the group's localized name and the account.
struct Request {
    system_directory: String,
    group: String,
    account: String,
    /// Whether `net.exe` can handle the account.
    supported: bool,
    /// A per-user registry key could turn the launch into something else.
    redirected: bool,
    owner: Option<isize>,
}

fn apply(
    change: AccessChange,
    request: &Request,
    elevator: &impl Elevator,
    in_group: impl FnOnce() -> Result<bool, AccessError>,
) -> Outcome {
    if !request.supported {
        tracing::warn!("this type of account cannot be changed");
        return Outcome::Failed;
    }
    if request.redirected {
        tracing::warn!("a per-user override of elevated launches; nothing was started");
        return Outcome::Failed;
    }
    let Some(parameters) = command::parameters(&request.group, &request.account, change) else {
        tracing::warn!("a name cannot be quoted for the group change");
        return Outcome::Failed;
    };
    let program = format!(r"{}\net.exe", request.system_directory);
    let directory = &request.system_directory;
    match elevator.run(&program, &parameters, directory, request.owner) {
        Ok(0) => {}
        Ok(code) => {
            tracing::warn!(code, "net.exe did not make the group change");
            return Outcome::Failed;
        }
        Err(LaunchError::Cancelled) => return Outcome::Cancelled,
        Err(LaunchError::Os(error)) => {
            tracing::warn!(code = error.code().0, "could not run net.exe");
            return Outcome::Failed;
        }
    }
    match in_group() {
        Ok(member) if member == (change == AccessChange::Add) => Outcome::Done,
        Ok(_) => {
            tracing::warn!("net.exe succeeded but the membership did not change");
            Outcome::Failed
        }
        Err(error) => {
            tracing::warn!(%error, "could not read the membership back");
            Outcome::Failed
        }
    }
}

#[cfg(test)]
mod tests;
