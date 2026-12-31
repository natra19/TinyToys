//! What the clipboard write of a code is given.

use tt_win::clipboard::{Item, Privacy, Retention};

/// A normal entry, as if the user had copied it: it enters the history and carries no
/// private flag and no TinyToys marker.
pub(crate) fn arguments(code: &str) -> (Vec<Item>, Retention, Privacy) {
    (
        vec![Item::Text(code.to_owned())],
        Retention::Normal,
        Privacy::default(),
    )
}

#[cfg(test)]
mod tests;
