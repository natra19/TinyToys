//! Import and export of files: reading a source, making what was imported, and writing an
//! export. Everything here blocks and runs off the UI thread. What a file holds is parsed by
//! `tt-http`; nothing is sent, downloaded or followed from here.

pub(crate) mod export;
pub(crate) mod names;
pub(crate) mod report;
pub(crate) mod source;
pub(crate) mod write;

#[cfg(test)]
pub(crate) mod tests;

/// Why nothing was made.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The user asked for it.
    Cancelled,
    /// The whole sentence for the dialog.
    Failed(String),
}

impl Stop {
    pub(crate) fn because(reason: &str) -> Self {
        Self::Failed(format!("Couldn't import: {reason}. Nothing was created."))
    }
}
