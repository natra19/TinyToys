//! What the controls and keys of the Format tab do.

use std::path::Path;
use std::sync::Arc;

use tt_core::settings::{CompareFormat, OutputView};
use tt_win::file_dialog::{Filter, Request};

use super::{FORMATS, FormatTab, Outcome, stored_indent};
use crate::text::Encoding;
use crate::ui::ViewerEvent;
use tt_format::{Error, Format, Indent, Style};

/// What the save dialog will write, taken when **Save as** was pressed.
pub(crate) struct Saving {
    pub(crate) text: Arc<str>,
    pub(crate) encoding: Encoding,
}

impl FormatTab {
    pub(crate) fn choose_format(&self, index: i32) {
        let chosen = usize::try_from(index - 1)
            .ok()
            .and_then(|i| FORMATS.get(i))
            .copied();
        self.state.borrow_mut().chosen = chosen;
        self.run();
    }

    pub(crate) fn choose_style(&self, index: i32) {
        self.state.borrow_mut().style = if index == 1 {
            Style::Minify
        } else {
            Style::Beautify
        };
        self.run();
    }

    pub(crate) fn choose_indent(&self, index: i32) {
        let indent = match index {
            1 => Indent::Four,
            2 => Indent::Tab,
            _ => Indent::Two,
        };
        self.state.borrow_mut().indent = indent;
        let stored = stored_indent(indent);
        self.shell
            .remember(move |s: &mut CompareFormat| s.indent = stored);
        self.run();
    }

    pub(crate) fn choose_view(&self, index: i32) {
        let view = if index == 1 {
            OutputView::Tree
        } else {
            OutputView::Text
        };
        self.state.borrow_mut().view = view;
        self.shell
            .remember(move |s: &mut CompareFormat| s.output_view = view);
        self.render();
        self.build_tree();
    }

    pub(crate) fn clear(&self) {
        self.state.borrow_mut().chosen = None;
        self.tree.clear_search();
        self.pane.clear();
        self.run();
    }

    pub(crate) fn go_to_error(&self) -> bool {
        let at = {
            let state = self.state.borrow();
            match &state.outcome {
                Outcome::Failed(Error::Syntax(error)) if !state.stale => Some(error.at),
                _ => None,
            }
        };
        if let Some(at) = at {
            self.pane.go_to(at.line, at.column);
        }
        at.is_some()
    }

    pub(crate) fn toggle_duplicates(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.duplicates_open = !state.duplicates_open;
        }
        self.render();
    }

    /// The result of the input as it is now.
    fn ready(&self) -> Option<(Arc<str>, Format)> {
        let state = self.state.borrow();
        match (&state.outcome, state.format) {
            (Outcome::Ready(output), Some(format)) if !state.stale => {
                Some((output.text.clone(), format))
            }
            _ => None,
        }
    }

    pub(crate) fn copy_result(&self) -> bool {
        let ready = self.ready();
        if let Some((text, _)) = &ready {
            self.shell.desktop().copy(text.to_string());
        }
        ready.is_some()
    }

    /// The dialog's request and what to write when it is answered.
    pub(crate) fn save_request(&self) -> Option<(Request, Saving)> {
        let (text, format) = self.ready()?;
        let source = self.pane.source();
        let extension = format.extension();
        let file_name = match source.name.as_deref() {
            Some(name) => {
                let stem = Path::new(name).file_stem().unwrap_or_default();
                format!("{}.formatted.{extension}", stem.to_string_lossy())
            }
            None => format!("untitled.{extension}"),
        };
        let filter = |name: &str, pattern: String| Filter {
            name: name.to_owned(),
            pattern,
        };
        let request = Request {
            filters: vec![
                filter(format.name(), format!("*.{extension}")),
                filter("All files", "*.*".to_owned()),
            ],
            file_name,
            default_extension: extension.to_owned(),
        };
        let saving = Saving {
            text,
            encoding: source.encoding,
        };
        Some((request, saving))
    }

    pub(crate) fn search(&self, query: &str) {
        self.tree.search(query);
    }

    /// Ctrl+F: only where there is a search field.
    pub(crate) fn focus_search(&self) -> bool {
        let shown = self.shows_tree();
        if shown {
            self.tree.focus_search();
        }
        shown
    }

    pub(crate) fn step_hit(&self, by: i32) {
        self.tree.step(by);
    }

    pub(crate) fn clear_search(&self) -> bool {
        self.shows_tree() && self.tree.clear_search()
    }

    pub(crate) fn expand_all(&self) {
        self.tree.expand_all();
    }

    pub(crate) fn collapse_all(&self) {
        self.tree.collapse_all();
    }

    pub(crate) fn copy_path(&self) -> bool {
        self.shows_tree() && self.tree.copy_path()
    }

    pub(crate) fn copy_value(&self) -> bool {
        let indent = self.state.borrow().indent;
        self.shows_tree() && self.tree.copy_value(indent)
    }

    fn shows_tree(&self) -> bool {
        let state = self.state.borrow();
        state.view == OutputView::Tree && !state.stale && self.tree.has_tree()
    }

    pub(crate) fn input_event(&self, event: ViewerEvent) -> bool {
        self.pane.event(event)
    }

    pub(crate) fn result_event(&self, event: ViewerEvent) -> bool {
        self.viewer.event(event)
    }

    pub(crate) fn tree_event(&self, event: ViewerEvent) -> bool {
        self.tree.viewer.event(event)
    }
}
