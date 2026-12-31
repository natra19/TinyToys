//! Search in names and values, without case.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{NodeId, NodeKind, Tree};
use crate::Error;
use crate::json::unescape;

/// The hits of a search: in order, and as a set for the rows to look themselves up.
#[derive(Debug, Default)]
pub struct Hits {
    pub list: Vec<NodeId>,
    pub set: Arc<HashSet<NodeId>>,
}

impl Tree {
    /// [`Tree::search`] with the set built too, so that both happen off the UI thread.
    ///
    /// # Errors
    /// `Cancelled`.
    pub fn hits(&self, query: &str, cancel: &AtomicBool) -> Result<Hits, Error> {
        let list = self.search(query, cancel)?;
        let set = Arc::new(list.iter().copied().collect());
        Ok(Hits { list, set })
    }

    /// The nodes whose name or value contains `query`, in document order. An empty query has
    /// no hits. Show one with [`Tree::reveal`].
    ///
    /// # Errors
    /// `Cancelled`.
    pub fn search(&self, query: &str, cancel: &AtomicBool) -> Result<Vec<NodeId>, Error> {
        let needle = query.to_lowercase();
        let mut hits = Vec::new();
        if needle.is_empty() {
            return Ok(hits);
        }
        let found = |text: &str| text.to_lowercase().contains(&needle);
        for (id, node) in (0_u32..).zip(&self.nodes) {
            if id.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            // An array index is not a name.
            let in_array = !self.xml && self.nodes[node.parent as usize].kind == NodeKind::Array;
            let named = id != 0 || self.xml;
            let hit = (named && !in_array && found(&self.name(id)))
                || match node.kind {
                    NodeKind::Object | NodeKind::Array => false,
                    NodeKind::String => found(&unescape(node.value.of(&self.source))),
                    _ => found(self.value_text(node)),
                };
            if hit {
                hits.push(NodeId(id));
            }
        }
        Ok(hits)
    }
}
