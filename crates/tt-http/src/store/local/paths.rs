//! What this PC keeps under the paths of a collection. An operation that puts an item at a path
//! takes a [`PathData`], so nothing can inherit what an earlier item there left behind.

use super::{LocalError, LocalStore, Protector, Secrets, State};
use crate::store::names::RelPath;
use crate::store::trust::CollectionKey;

/// Values, hosts and settings survive a delete, so that a restore from the Recycle Bin finds
/// them; they are dropped when the path gets another item.
pub trait PathData {
    /// Another item is about to be at `rel`: what is left there is dropped and saved.
    fn claim(&mut self, rel: &RelPath) -> Result<(), LocalError>;

    /// The item at `from` is now at `to`: what it has goes with it.
    fn moved(&mut self, from: &RelPath, to: &RelPath) -> Result<(), LocalError>;
}

/// The secrets and state the module holds, changed and written together.
pub struct LocalData<'a, P> {
    pub store: &'a LocalStore<P>,
    /// `None` for a collection without an id, which has nothing kept.
    pub key: Option<&'a CollectionKey>,
    pub secrets: &'a mut Secrets,
    pub state: &'a mut State,
}

impl<P: Protector> PathData for LocalData<'_, P> {
    fn claim(&mut self, rel: &RelPath) -> Result<(), LocalError> {
        let Some(key) = self.key else {
            return Ok(());
        };
        // Changed only once written, so that a retry after a failure writes again.
        let mut secrets = self.secrets.clone();
        if secrets.removed(key, rel) {
            self.store.save_secrets(&secrets)?;
            *self.secrets = secrets;
        }
        let mut state = self.state.clone();
        if state.removed(key, rel) {
            self.store.save_state(&state)?;
            *self.state = state;
        }
        Ok(())
    }

    fn moved(&mut self, from: &RelPath, to: &RelPath) -> Result<(), LocalError> {
        let Some(key) = self.key else {
            return Ok(());
        };
        self.secrets.moved(key, from, to);
        self.state.moved(key, from, to);
        if self.secrets.holds(key) {
            self.store.save_secrets(self.secrets)?;
        }
        self.store.save_state(self.state)
    }
}
