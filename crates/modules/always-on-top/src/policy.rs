//! What the toggle hotkey does, as a pure function.

use tt_win::pins::Candidate;

/// What the list knows about a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// Pinned, or about to be.
    On,
    /// Being unpinned.
    Off,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision<'a> {
    NoWindow,
    Unpin(isize),
    Excluded(&'a str),
    Elevated,
    AlreadyTopmost,
    Pin(isize),
}

/// The order of the spec: no window; unpin what is pinned (the window or one of its owners);
/// excluded; elevated; topmost by someone else; pin.
pub(crate) fn decide<'a>(
    candidate: Option<&'a Candidate>,
    held: impl Fn(isize) -> Option<Held>,
    excluded: &[String],
) -> Decision<'a> {
    let Some(target) = candidate else {
        return Decision::NoWindow;
    };
    let chain = || std::iter::once(target.window).chain(target.owners.iter().copied());
    if let Some(window) = chain().find(|window| held(*window) == Some(Held::On)) {
        return Decision::Unpin(window);
    }
    if is_excluded(&target.exe, excluded) {
        return Decision::Excluded(&target.exe);
    }
    if target.elevated {
        return Decision::Elevated;
    }
    // still topmost because of us while the unpin is on its way
    if let Some(window) = chain().find(|window| held(*window) == Some(Held::Off)) {
        return Decision::Pin(window);
    }
    if target.topmost {
        return Decision::AlreadyTopmost;
    }
    Decision::Pin(target.window)
}

/// Exe names are compared whole, ignoring case.
pub(crate) fn is_excluded(exe: &str, excluded: &[String]) -> bool {
    let exe = exe.to_lowercase();
    excluded.iter().any(|name| name.to_lowercase() == exe)
}

#[cfg(test)]
mod tests;
