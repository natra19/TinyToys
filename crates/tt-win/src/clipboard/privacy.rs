//! The password-manager exclusion formats and the own-write marker.

use super::OWN_WRITE;
use super::formats::register_format;
use super::open::OpenedClipboard;

const EXCLUDE: &str = "ExcludeClipboardContentFromMonitorProcessing";
const HISTORY: &str = "CanIncludeInClipboardHistory";
const CLOUD: &str = "CanUploadToCloudClipboard";

/// The exclusion formats of one clipboard, kept so writes can carry them over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Privacy {
    exclude: Option<Vec<u8>>,
    history: Option<Vec<u8>>,
    cloud: Option<Vec<u8>>,
    /// The original privacy recorded by a TinyToys write, if this was one.
    own_write: Option<bool>,
}

fn is_zero(flag: &Option<Vec<u8>>) -> bool {
    flag.as_ref()
        .is_some_and(|data| data.iter().take(4).all(|&b| b == 0))
}

impl Privacy {
    /// The flags of content that another program marked as excluded from monitoring.
    pub fn excluded() -> Self {
        Self {
            exclude: Some(vec![0; 4]),
            ..Self::default()
        }
    }

    /// Private content must not be previewed, logged, stored or collected.
    pub fn is_private(&self) -> bool {
        match self.own_write {
            // Our temporary writes add the exclusion format to public content.
            Some(original_private) => original_private,
            None => self.flags_private(),
        }
    }

    fn flags_private(&self) -> bool {
        self.exclude.is_some() || is_zero(&self.history) || is_zero(&self.cloud)
    }

    /// Written by TinyToys as a temporary or restoring write.
    pub fn is_own_write(&self) -> bool {
        self.own_write.is_some()
    }

    pub(crate) fn read(clipboard: &OpenedClipboard, formats: &[u32]) -> Self {
        let flag = |name: &str| {
            let id = register_format(name);
            // A present but unreadable flag counts as set: assume private.
            formats
                .contains(&id)
                .then(|| clipboard.bytes(id).unwrap_or_else(|| vec![0; 4]))
        };
        Self {
            exclude: flag(EXCLUDE),
            history: flag(HISTORY),
            cloud: flag(CLOUD),
            own_write: {
                let id = register_format(OWN_WRITE);
                formats
                    .contains(&id)
                    .then(|| original_was_private(clipboard.bytes(id).as_deref()))
            },
        }
    }

    /// Ids this type reads and writes, so snapshots handle them apart.
    pub(crate) fn format_ids() -> [u32; 4] {
        [EXCLUDE, HISTORY, CLOUD, OWN_WRITE].map(register_format)
    }

    /// The formats to add to a write of content with these flags. `marked` adds
    /// the exclusion format and the own-write marker.
    pub(crate) fn formats_to_write(&self, marked: bool) -> Vec<(&'static str, Vec<u8>)> {
        // Public content keeps whatever harmless flags it had (value 1).
        let private = self.is_private();
        let keep_exclude = private || !self.is_own_write();
        let mut out: Vec<(&'static str, Vec<u8>)> = Vec::new();
        let exclude = self.exclude.clone().filter(|_| keep_exclude);
        if let Some(data) = exclude.or_else(|| marked.then(|| vec![0; 4])) {
            out.push((EXCLUDE, data));
        }
        if let Some(data) = &self.history {
            out.push((HISTORY, data.clone()));
        }
        if let Some(data) = &self.cloud {
            out.push((CLOUD, data.clone()));
        }
        if marked {
            out.push((OWN_WRITE, u32::from(private).to_le_bytes().to_vec()));
        }
        out
    }
}

/// What the own-write marker says; an unreadable one counts as private.
fn original_was_private(marker: Option<&[u8]>) -> bool {
    marker.is_none_or(|data| data.first() != Some(&0))
}

#[cfg(test)]
mod tests;
