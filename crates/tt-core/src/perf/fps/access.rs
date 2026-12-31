//! Membership of Performance Log Users, and what the settings page says about it.

/// What Windows says about the account and the group, read each time and never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Membership {
    /// The account is a direct member of the group.
    pub in_group: bool,
    /// The group is enabled in this process's token; it gets there at sign-in.
    pub in_token: bool,
    /// Whether this type of account can be added or removed at all.
    pub supported: bool,
}

/// No membership, on an account that can be changed.
impl Default for Membership {
    fn default() -> Self {
        Self {
            in_group: false,
            in_token: false,
            supported: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessChange {
    Add,
    Remove,
}

impl AccessChange {
    /// Whether the membership already is what this change asks for.
    fn is_reflected_in(self, membership: Membership) -> bool {
        membership.in_group == (self == Self::Add)
    }
}

/// The last thing that happened in this run of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FpsStep {
    #[default]
    Nothing,
    /// The change is waiting for Windows.
    Changing(AccessChange),
    /// Windows made the change and it was read back.
    Changed(AccessChange),
    /// The user did not allow the prompt.
    Cancelled(AccessChange),
    /// A policy or another failure stopped the change.
    Failed(AccessChange),
    /// Starting the trace was denied.
    CaptureDenied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpsAccess {
    Off,
    Waiting,
    Refused,
    SignOutNeeded,
    Active,
    Blocked,
    AlreadyHad,
    Removing,
    RemovedUntilSignOut,
    /// No access, and TinyToys cannot add this type of account.
    Unsupported,
}

impl FpsAccess {
    /// `added_by_app` is the persisted flag; see [`added_by_app_before_add`]. Which actions
    /// a state offers also depends on it: Remove access only when it is true.
    pub fn derive(membership: Membership, added_by_app: bool, step: FpsStep) -> Self {
        let nothing_to_keep = !membership.in_group && !membership.in_token;
        match step {
            FpsStep::Changing(AccessChange::Add) => return Self::Waiting,
            FpsStep::Changing(AccessChange::Remove) => return Self::Removing,
            _ if nothing_to_keep && !membership.supported => return Self::Unsupported,
            FpsStep::Cancelled(change) if !change.is_reflected_in(membership) => {
                return Self::Refused;
            }
            FpsStep::Failed(change) if !change.is_reflected_in(membership) => {
                // A removal that did not happen leaves FPS as it was: nothing is blocked.
                return match change {
                    AccessChange::Add => Self::Blocked,
                    AccessChange::Remove => Self::Refused,
                };
            }
            FpsStep::CaptureDenied if membership.in_token => return Self::Blocked,
            FpsStep::Changed(AccessChange::Remove)
                if !membership.in_group && membership.in_token =>
            {
                return Self::RemovedUntilSignOut;
            }
            FpsStep::Nothing
            | FpsStep::Changed(_)
            | FpsStep::Cancelled(_)
            | FpsStep::Failed(_)
            | FpsStep::CaptureDenied => {}
        }
        match (membership.in_group, membership.in_token) {
            (true, false) => Self::SignOutNeeded,
            (true, true) if added_by_app => Self::Active,
            // Without direct membership, access that was never ours comes from elsewhere,
            // such as a domain group inside the local one.
            (false, true) if added_by_app => Self::RemovedUntilSignOut,
            (_, true) => Self::AlreadyHad,
            (false, false) => Self::Off,
        }
    }
}

/// Whether frames can be captured, whatever the page says: the process token has the group
/// and Windows has not refused the trace. A refused or failed removal changes nothing here;
/// a finished one stops the capture, although the token keeps the group until sign-out.
pub fn may_capture(membership: Membership, added_by_app: bool, step: FpsStep) -> bool {
    let removed = added_by_app && !membership.in_group;
    membership.in_token && !removed && step != FpsStep::CaptureDenied
}

/// The persisted `fps_added_by_app` to save before an add is launched, from a fresh read.
/// Saved first so that quitting while the prompt is open, or a failed read-back, does not
/// lose who added the account.
pub fn added_by_app_before_add(membership: Membership, previous: bool) -> bool {
    previous || (membership.supported && !membership.in_group)
}

/// The persisted `fps_added_by_app` after any read, except one made while a change is still
/// running. Neither group nor token clears it, which covers a cancelled or failed add. It
/// outlives a removal while the token still has the group, so that a restart can tell
/// "removed, not yet signed out" from access that was never ours.
pub fn added_by_app_after_read(membership: Membership, previous: bool) -> bool {
    previous && (membership.in_group || membership.in_token)
}
