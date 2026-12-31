//! The visible rows of the tree, searched or not.

use tt_http::store::{Node, RelPath};

use super::{Book, Books, Target};

pub(crate) const COLLECTION: i32 = 0;
pub(crate) const FOLDER: i32 = 1;
pub(crate) const REQUEST: i32 = 2;

#[derive(Debug)]
pub(crate) struct Row {
    pub(crate) target: Target,
    pub(crate) depth: i32,
    pub(crate) kind: i32,
    pub(crate) name: String,
    pub(crate) method: String,
    pub(crate) expanded: bool,
    pub(crate) warning: bool,
}

struct Walk<'a> {
    book: &'a Book,
    query: String,
    rows: Vec<Row>,
    matches: usize,
}

impl Walk<'_> {
    fn nodes(&mut self, nodes: &[Node], depth: i32) {
        for node in nodes {
            match node {
                Node::Request(request) => {
                    let (method, url) = request.file.as_ref().map_or(("", ""), |file| {
                        (file.model.method.as_str(), file.model.url.as_str())
                    });
                    if !self.query.is_empty() {
                        let found = request.name.to_lowercase().contains(&self.query)
                            || url.to_lowercase().contains(&self.query);
                        if !found {
                            continue;
                        }
                        self.matches += 1;
                    }
                    self.rows.push(Row {
                        target: Target::Request(self.book.root().into(), request.path.clone()),
                        depth,
                        kind: REQUEST,
                        name: request.name.clone(),
                        method: method.to_owned(),
                        expanded: false,
                        warning: request.file.is_err(),
                    });
                }
                Node::Folder(folder) => {
                    let searching = !self.query.is_empty();
                    let open = searching || self.book.expanded.contains(&folder.path.to_string());
                    let at = self.rows.len();
                    self.rows.push(Row {
                        target: Target::Folder(self.book.root().into(), folder.path.clone()),
                        depth,
                        kind: FOLDER,
                        name: folder.name.clone(),
                        method: String::new(),
                        expanded: open,
                        warning: folder.file.as_ref().is_some_and(Result::is_err),
                    });
                    if open {
                        self.nodes(&folder.children, depth + 1);
                    }
                    // a folder is shown in a search only for what is found in it
                    if searching && self.rows.len() == at + 1 {
                        self.rows.pop();
                    }
                }
            }
        }
    }
}

/// The rows, and how many requests a search found.
pub(crate) fn rows(books: &Books) -> (Vec<Row>, usize) {
    let query = books.query.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut matches = 0;
    for book in &books.list {
        let open = !query.is_empty() || book.expanded.contains(&RelPath::root().to_string());
        rows.push(Row {
            target: Target::Collection(book.root().into()),
            depth: 0,
            kind: COLLECTION,
            name: book.name().to_owned(),
            method: String::new(),
            expanded: open,
            warning: book.tree.file.is_err(),
        });
        if open {
            let mut walk = Walk {
                book,
                query: query.clone(),
                rows: Vec::new(),
                matches: 0,
            };
            walk.nodes(&book.tree.children, 1);
            matches += walk.matches;
            rows.append(&mut walk.rows);
        }
    }
    for path in &books.missing {
        rows.push(Row {
            target: Target::Missing(path.clone()),
            depth: 0,
            kind: COLLECTION,
            name: path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned(),
            method: String::new(),
            expanded: false,
            warning: true,
        });
    }
    (rows, matches)
}

/// `Skipped N links that lead outside the collection.` and what else was left out.
pub(crate) fn notes(books: &Books) -> String {
    let outside: usize = books.list.iter().map(|book| book.tree.links_outside).sum();
    let inside: usize = books.list.iter().map(|book| book.tree.links_inside).sum();
    let mut lines = Vec::new();
    match outside {
        0 => {}
        1 => lines.push("Skipped 1 link that leads outside the collection.".to_owned()),
        n => lines.push(format!(
            "Skipped {n} links that lead outside the collection."
        )),
    }
    match inside {
        0 => {}
        1 => lines.push("Skipped 1 link inside the collection.".to_owned()),
        n => lines.push(format!("Skipped {n} links inside the collection.")),
    }
    if books.list.iter().any(|book| book.tree.truncated) {
        lines.push("Some items were left out: the collection is too large.".to_owned());
    }
    lines.join(" ")
}
