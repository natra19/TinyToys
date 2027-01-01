//! Which files are selected. Kept by path, so that a re-read of the folder keeps it. Pure.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct Selection {
    chosen: HashSet<PathBuf>,
    /// Where a range starts.
    anchor: Option<PathBuf>,
}

impl Selection {
    pub(crate) fn len(&self) -> usize {
        self.chosen.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chosen.is_empty()
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        self.chosen.contains(path)
    }

    pub(crate) fn clear(&mut self) {
        self.chosen.clear();
        self.anchor = None;
    }

    pub(crate) fn toggle(&mut self, path: &Path) {
        if !self.chosen.remove(path) {
            self.chosen.insert(path.to_path_buf());
        }
        self.anchor = Some(path.to_path_buf());
    }

    /// Everything from the anchor, or from `otherwise`, to `to`, in the order shown.
    pub(crate) fn range(&mut self, order: &[&Path], to: &Path, otherwise: Option<&Path>) {
        let at = |path: &Path| order.iter().position(|&p| p == path);
        let from = self
            .anchor
            .as_deref()
            .filter(|a| at(a).is_some())
            .or(otherwise)
            .unwrap_or(to)
            .to_path_buf();
        let (Some(a), Some(b)) = (at(&from), at(to)) else {
            return;
        };
        self.chosen = order[a.min(b)..=a.max(b)]
            .iter()
            .map(|p| p.to_path_buf())
            .collect();
        self.anchor = Some(from);
    }

    pub(crate) fn all(&mut self, order: &[&Path]) {
        self.chosen = order.iter().map(|p| p.to_path_buf()).collect();
    }

    /// Forgets what `keep` does not know.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Path) -> bool) {
        self.chosen.retain(|path| keep(path));
        if self.anchor.as_deref().is_some_and(|a| !keep(a)) {
            self.anchor = None;
        }
    }

    pub(crate) fn rename(&mut self, from: &Path, to: &Path) {
        if self.chosen.remove(from) {
            self.chosen.insert(to.to_path_buf());
        }
        if self.anchor.as_deref() == Some(from) {
            self.anchor = Some(to.to_path_buf());
        }
    }
}
