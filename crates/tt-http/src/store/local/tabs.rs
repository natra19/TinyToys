//! `tabs.bin`: the open tabs with their unsaved edits.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::RequestLocal;
use crate::model::Request;
use crate::store::conflicts::Stamp;
use crate::store::files;
use crate::store::names::RelPath;

const VERSION: u32 = 1;

#[derive(Clone)]
pub struct Tab {
    /// Root of the collection; `None` for an unsaved request.
    pub collection: Option<PathBuf>,
    pub path: Option<RelPath>,
    /// The file as the tab read it, so a change made meanwhile is noticed.
    pub stamp: Option<Stamp>,
    pub preview: bool,
    pub unsaved: bool,
    /// What the tab shows, edits included.
    pub request: Request,
    /// Settings of a request that has no file yet.
    pub local: RequestLocal,
}

impl std::fmt::Debug for Tab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tab(..)")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tabs {
    pub active: usize,
    pub tabs: Vec<Tab>,
}

#[derive(Serialize, Deserialize)]
struct StoredTab {
    collection: Option<PathBuf>,
    path: Option<String>,
    stamp: Option<String>,
    preview: bool,
    unsaved: bool,
    request: String,
    local: RequestLocal,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    active: usize,
    tabs: Vec<StoredTab>,
}

impl Tabs {
    pub(super) fn encode(&self) -> io::Result<Vec<u8>> {
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                Ok(StoredTab {
                    collection: tab.collection.clone(),
                    path: tab.path.as_ref().map(RelPath::to_string),
                    stamp: tab.stamp.map(|stamp| stamp.to_string()),
                    preview: tab.preview,
                    unsaved: tab.unsaved,
                    request: files::request_to_text(&tab.request)
                        .map_err(|_| io::ErrorKind::InvalidData)?,
                    local: tab.local.clone(),
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        serde_json::to_vec(&Stored {
            version: VERSION,
            active: self.active,
            tabs,
        })
        .map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        let stored: Stored = serde_json::from_slice(bytes).ok()?;
        if stored.version != VERSION {
            return None;
        }
        let tabs = stored
            .tabs
            .into_iter()
            .map(|tab| {
                Some(Tab {
                    collection: tab.collection,
                    path: match tab.path {
                        Some(path) => Some(RelPath::parse(&path)?),
                        None => None,
                    },
                    stamp: tab.stamp.and_then(|stamp| stamp.parse().ok()),
                    preview: tab.preview,
                    unsaved: tab.unsaved,
                    request: files::request_from_text(&tab.request).ok()?,
                    local: tab.local,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            active: stored.active,
            tabs,
        })
    }
}
