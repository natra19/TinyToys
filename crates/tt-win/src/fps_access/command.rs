//! The argument string of `net.exe localgroup`.

use super::AccessChange;

/// `None` if a name could break out of its quotes, or is empty.
pub(super) fn parameters(group: &str, account: &str, change: AccessChange) -> Option<String> {
    // A trailing backslash would escape the closing quote.
    let unsafe_name = |name: &str| {
        name.is_empty()
            || name.contains('"')
            || name.ends_with('\\')
            || name.chars().any(char::is_control)
    };
    if unsafe_name(group) || unsafe_name(account) {
        return None;
    }
    let flag = match change {
        AccessChange::Add => "/add",
        AccessChange::Remove => "/delete",
    };
    Some(format!("localgroup \"{group}\" \"{account}\" {flag}"))
}
