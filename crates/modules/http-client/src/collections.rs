//! The open collections as the window holds them, and the rows of the tree. No IO here: trees
//! are loaded on the disk thread.

pub(crate) mod drag;
pub(crate) mod save;
pub(crate) mod tree;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tt_http::store::trust::CollectionKey;
use tt_http::store::{
    CollectionDir, EnvironmentNode, FileError, FolderNode, Node, RelPath, RequestNode, Tree,
};

/// The file name without `.toml`.
pub(crate) fn stem(name: &str) -> &str {
    name.strip_suffix(".toml").unwrap_or(name)
}

/// What a row of the tree stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Collection(PathBuf),
    Folder(PathBuf, RelPath),
    Request(PathBuf, RelPath),
    /// A collection whose folder is not there, by its path.
    Missing(String),
}

impl Target {
    pub(crate) fn root(&self) -> Option<&Path> {
        match self {
            Self::Collection(root) | Self::Folder(root, _) | Self::Request(root, _) => Some(root),
            Self::Missing(_) => None,
        }
    }

    pub(crate) fn rel(&self) -> RelPath {
        match self {
            Self::Folder(_, rel) | Self::Request(_, rel) => rel.clone(),
            Self::Collection(_) | Self::Missing(_) => RelPath::root(),
        }
    }
}

/// One open collection.
pub(crate) struct Book {
    pub(crate) dir: CollectionDir,
    pub(crate) tree: Arc<Tree>,
    /// Relative paths of the folders that are open; `""` is the collection itself.
    pub(crate) expanded: BTreeSet<String>,
    /// Stem of the active environment's file.
    pub(crate) environment: Option<String>,
}

fn find<'a>(nodes: &'a [Node], rel: &RelPath) -> Option<&'a Node> {
    for node in nodes {
        if node.path() == rel {
            return Some(node);
        }
        if let Node::Folder(folder) = node
            && rel.starts_with(&folder.path)
        {
            return find(&folder.children, rel);
        }
    }
    None
}

impl Book {
    pub(crate) fn root(&self) -> &Path {
        self.dir.root()
    }

    /// `None` for a collection without an id: it gets no secrets and no trust.
    pub(crate) fn key(&self) -> Option<CollectionKey> {
        let file = self.tree.file.as_ref().ok()?;
        CollectionKey::new(&file.model.id, self.root())
    }

    pub(crate) fn node(&self, rel: &RelPath) -> Option<&Node> {
        find(&self.tree.children, rel)
    }

    pub(crate) fn request(&self, rel: &RelPath) -> Option<&RequestNode> {
        match self.node(rel)? {
            Node::Request(request) => Some(request),
            Node::Folder(_) => None,
        }
    }

    pub(crate) fn folder(&self, rel: &RelPath) -> Option<&FolderNode> {
        match self.node(rel)? {
            Node::Folder(folder) => Some(folder),
            Node::Request(_) => None,
        }
    }

    /// The folders `rel` is in, outermost first.
    pub(crate) fn folders_of(&self, rel: &RelPath) -> Vec<&FolderNode> {
        let mut chain = Vec::new();
        let mut at = rel.parent();
        while !at.is_root() {
            if let Some(folder) = self.folder(&at) {
                chain.push(folder);
            }
            at = at.parent();
        }
        chain.reverse();
        chain
    }

    pub(crate) fn environment_node(&self) -> Option<&EnvironmentNode> {
        let wanted = self.environment.as_deref()?;
        self.tree
            .environments
            .iter()
            .find(|environment| stem(environment.path.name()) == wanted)
    }

    pub(crate) fn name(&self) -> &str {
        &self.tree.name
    }
}

/// `Can't read x.toml. Line L, column C: <reason>. The file is left as it is.`
pub(crate) fn cannot_read(file: &str, error: &FileError) -> String {
    let file = crate::trust::text::name(file);
    let reason = match error {
        FileError::Invalid {
            line,
            column,
            reason,
        } => format!(
            "Line {line}, column {column}: {}",
            crate::trust::text::shown(reason.trim_end_matches('.'), 160)
        ),
        other => other.to_string().trim_end_matches('.').to_owned(),
    };
    format!("Can't read {file}. {reason}. The file is left as it is.")
}

/// Every open collection, and what of the tree is selected and searched.
#[derive(Default)]
pub(crate) struct Books {
    pub(crate) list: Vec<Book>,
    /// Stored as open, but the folder is not there.
    pub(crate) missing: Vec<String>,
    pub(crate) selected: Option<Target>,
    pub(crate) query: String,
}

impl Books {
    pub(crate) fn get(&self, root: &Path) -> Option<&Book> {
        self.list.iter().find(|book| book.root() == root)
    }

    pub(crate) fn get_mut(&mut self, root: &Path) -> Option<&mut Book> {
        self.list.iter_mut().find(|book| book.root() == root)
    }

    /// The collection the environments view and picker work on: the given one, else the
    /// selected one, else the first.
    pub(crate) fn context(&self, preferred: Option<&Path>) -> Option<&Book> {
        preferred
            .or_else(|| self.selected.as_ref().and_then(Target::root))
            .and_then(|root| self.get(root))
            .or_else(|| self.list.first())
    }
}
