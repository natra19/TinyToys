//! The add picker's list: tool actions and installed apps, searched and selected.

use std::rc::Rc;

use tt_core::ModuleId;
use tt_core::fold::fold;
use tt_core::quick_access::{Item, ItemRef, Target, ToolAction};
use tt_win::shell_items::App;

use super::State;
use crate::host::ToolState;

#[derive(Clone)]
pub(crate) enum Apps {
    Reading,
    Ready(Rc<Vec<App>>),
    Failed,
}

#[derive(Clone)]
pub(crate) struct Picker {
    pub query: String,
    /// The folder to add to; `None` is Pinned.
    pub target: Option<usize>,
    /// Position among the rows that can be chosen.
    pub selected: usize,
    pub apps: Apps,
    /// Locating an app item: the chosen app takes its place.
    pub replace: Option<ItemRef>,
    /// Tools that are not in the build: their actions are not listed.
    absent: Vec<ModuleId>,
}

/// A row that can be chosen.
pub(crate) enum Entry<'a> {
    Action(ToolAction),
    App(&'a App),
}

impl Entry<'_> {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Action(action) => action.name(),
            Self::App(app) => &app.name,
        }
    }

    /// The item that choosing the row pins.
    pub(crate) fn item(&self) -> Item {
        match self {
            Self::Action(action) => Item::new(Target::Action(*action), None),
            Self::App(app) => Item::new(Target::App(app.app_id.clone()), Some(app.name.clone())),
        }
    }
}

impl Picker {
    pub(crate) fn new(target: Option<usize>, replace: Option<ItemRef>) -> Self {
        Self {
            query: String::new(),
            target,
            selected: 0,
            apps: Apps::Reading,
            replace,
            absent: Vec::new(),
        }
    }

    /// The rows that match, tool actions first.
    pub(crate) fn entries(&self) -> Vec<Entry<'_>> {
        let query = fold(self.query.trim());
        let matches = |name: &str| fold(name).contains(&query);
        let actions = ToolAction::ALL
            .iter()
            .filter(|action| self.replace.is_none() && matches(action.name()))
            .filter(|action| !self.absent.contains(&action.module()))
            .map(|action| Entry::Action(*action));
        let apps = match &self.apps {
            Apps::Ready(apps) => apps.as_slice(),
            Apps::Reading | Apps::Failed => &[],
        };
        let apps = apps.iter().filter(|app| matches(&app.name)).map(Entry::App);
        actions.chain(apps).collect()
    }

    pub(crate) fn step(&mut self, down: bool) {
        let count = self.entries().len();
        self.selected = if down {
            (self.selected + 1).min(count.saturating_sub(1))
        } else {
            self.selected.saturating_sub(1)
        };
    }

    pub(crate) fn search(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.selected = 0;
    }
}

impl State {
    /// A picker that offers what this build has.
    pub(crate) fn new_picker(&self, target: Option<usize>, replace: Option<ItemRef>) -> Picker {
        let mut picker = Picker::new(target, replace);
        picker.absent = self
            .tools
            .iter()
            .filter(|(_, state)| **state == ToolState::Absent)
            .map(|(module, _)| *module)
            .collect();
        picker
    }

    /// The places `Add to` offers: Pinned, then the folders.
    pub(crate) fn targets(&self) -> Vec<(Option<usize>, String)> {
        let groups = self.board().groups.iter().enumerate();
        let folders = groups
            .filter(|(g, _)| !self.board().is_loose(*g))
            .map(|(g, group)| (Some(g), group.name.clone()));
        std::iter::once((None, "Pinned".to_owned()))
            .chain(folders)
            .collect()
    }
}
