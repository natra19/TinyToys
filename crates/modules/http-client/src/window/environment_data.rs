//! A change of a collection's files, seen by what this PC keeps: what belongs to an
//! environment follows it to a new name and goes when it goes.

use tt_http::store::RelPath;
use tt_http::store::local::{LocalData, LocalError, LocalStore, PathData};
use tt_http::store::trust::CollectionKey;

use crate::adapters::Dpapi;
use crate::trust::local::{Kept, environment_of};

pub(crate) struct KeptData<'a> {
    pub(crate) store: &'a LocalStore<Dpapi>,
    /// `None` for a collection without an id.
    pub(crate) key: Option<&'a CollectionKey>,
    /// Where its captured values and cookies are kept.
    pub(crate) own: Option<&'a CollectionKey>,
    pub(crate) kept: &'a mut Kept,
    /// An environment's values or cookies changed: both files are to be written.
    pub(crate) touched: bool,
}

impl KeptData<'_> {
    fn data(&mut self) -> LocalData<'_, Dpapi> {
        LocalData {
            store: self.store,
            key: self.key,
            secrets: &mut self.kept.secrets,
            state: &mut self.kept.state,
        }
    }
}

impl PathData for KeptData<'_> {
    fn claim(&mut self, rel: &RelPath) -> Result<(), LocalError> {
        let claimed = self.data().claim(rel);
        if let (Some(own), Some(environment)) = (self.own, environment_of(rel)) {
            self.kept.environment_gone(own, environment);
            self.touched = true;
        }
        claimed
    }

    fn moved(&mut self, from: &RelPath, to: &RelPath) -> Result<(), LocalError> {
        if let Some(own) = self.own {
            self.kept.environment_moved(own, from, to);
            self.touched |= environment_of(from).is_some();
        }
        self.data().moved(from, to)
    }
}
