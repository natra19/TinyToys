//! Moving in the tree, and the forms opened from it.

use super::Inner;
use super::asking::{Form, FormKind, Place};
use super::books::Change;
use super::state::Dialog;
use super::tree_actions::Titled;
use crate::collections::Target;
use crate::trust::text;
use std::path::Path;
use tt_http::model::{Auth, FORMAT, Folder};
use tt_http::store::{Node, RelPath};

impl Inner {
    pub(super) fn open_move(&self, target: &Target) {
        let Some(root) = target.root() else { return };
        let rel = target.rel();
        let mut choices = Vec::new();
        if let Some(book) = self.state.borrow().books.get(root) {
            folders(root, book.name(), &book.tree.children, &mut choices);
        }
        choices.retain(|(_, place)| {
            matches!(place, Place::Folder(_, folder)
                if !folder.starts_with(&rel) || rel.is_root())
                && !matches!(place, Place::Folder(_, folder) if *folder == rel.parent())
        });
        let mut form = Form::new(FormKind::Move(target.clone()), "Move to", "Move");
        if choices.is_empty() {
            form.note = "There is no other folder to move it to.".to_owned();
            form.primary = "";
        }
        form.choices = choices;
        self.ask(Dialog::Form(form));
    }

    /// `Alt+↑/↓`: one place among its siblings.
    pub(super) fn reorder(&self, target: &Target, down: bool) {
        let Some(root) = target.root() else { return };
        let rel = target.rel();
        let parent = rel.parent();
        let names: Vec<String> = {
            let state = self.state.borrow();
            let Some(book) = state.books.get(root) else {
                return;
            };
            let siblings = if parent.is_root() {
                &book.tree.children[..]
            } else {
                book.folder(&parent).map_or(&[][..], |f| &f.children[..])
            };
            siblings
                .iter()
                .map(|node| node.path().name().to_owned())
                .collect()
        };
        let Some(at) = names.iter().position(|name| name == rel.name()) else {
            return;
        };
        let other = if down { at + 1 } else { at.wrapping_sub(1) };
        if other >= names.len() {
            return;
        }
        let mut names = names;
        names.swap(at, other);
        self.operate(root, move |dir, _| {
            dir.reorder(&parent, &names).map(|()| Change::Nothing)
        });
    }

    /// The forms of the tree; `false` keeps the form open.
    pub(crate) fn submit_tree_form(&self, form: &Form) -> bool {
        let name = form.value.trim().to_owned();
        let place = form
            .choices
            .get(form.chosen)
            .map(|(_, place)| place.clone());
        match &form.kind {
            FormKind::NewCollection => {
                if name.is_empty() {
                    return false;
                }
                self.create_collection(name);
            }
            FormKind::Rename(target) => {
                let Some(root) = target.root() else {
                    return true;
                };
                if name.is_empty() {
                    return false;
                }
                let rel = target.rel();
                let kind = match target {
                    Target::Request(..) if rel.parts()[0] == "environments" => Titled::Environment,
                    Target::Request(..) => Titled::Request,
                    _ => Titled::Other,
                };
                self.operate(root, move |dir, data| {
                    let before = kind.stamp(dir, &rel);
                    let moved = dir.rename(&rel, &name, data)?;
                    let rewritten = before.and_then(|before| kind.read(dir, &moved.to, before));
                    Ok(Change::Moved {
                        from: moved.from,
                        to: moved.to,
                        rewritten: rewritten.map(Box::new),
                    })
                });
            }
            FormKind::NewFolder(root, parent) => {
                if name.is_empty() {
                    return false;
                }
                let parent = parent.clone();
                if let Some(book) = self.state.borrow_mut().books.get_mut(root) {
                    book.expanded.insert(RelPath::root().to_string());
                    book.expanded.insert(parent.to_string());
                }
                let folder = Folder {
                    format: FORMAT,
                    name,
                    order: Vec::new(),
                    auth: Auth::Inherit,
                    headers: Vec::new(),
                    variables: Vec::new(),
                };
                self.operate(root, move |dir, data| {
                    dir.create_folder(&parent, &folder, data)
                        .map(|_| Change::Nothing)
                });
            }
            FormKind::Move(target) => {
                let (Some(root), Some(Place::Folder(_, folder))) = (target.root(), place) else {
                    return true;
                };
                let rel = target.rel();
                self.operate(root, move |dir, data| {
                    let moved = dir.move_to(&rel, &folder, None, data)?;
                    Ok(Change::Moved {
                        from: moved.from,
                        to: moved.to,
                        rewritten: None,
                    })
                });
            }
            _ => {}
        }
        true
    }

    /// Where a request may be saved: every folder of every open collection.
    pub(crate) fn save_places(&self) -> Vec<(String, Place)> {
        let state = self.state.borrow();
        let mut choices = Vec::new();
        for book in &state.books.list {
            folders(book.root(), book.name(), &book.tree.children, &mut choices);
        }
        choices
    }
}

/// The collection and every folder in it, to choose from.
fn folders(root: &Path, name: &str, nodes: &[Node], out: &mut Vec<(String, Place)>) {
    out.push((
        text::name(name),
        Place::Folder(root.into(), RelPath::root()),
    ));
    fn walk(root: &Path, nodes: &[Node], depth: usize, out: &mut Vec<(String, Place)>) {
        for node in nodes {
            if let Node::Folder(folder) = node {
                let label = format!("{}{}", "    ".repeat(depth), text::name(&folder.name));
                out.push((label, Place::Folder(root.into(), folder.path.clone())));
                walk(root, &folder.children, depth + 1, out);
            }
        }
    }
    walk(root, nodes, 1, out);
}
