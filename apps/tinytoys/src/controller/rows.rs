//! What the pages show for each shortcut and tool.

use tt_core::fold::contains_folded;
use tt_core::{Hotkey, ModuleId};

use super::{Controller, Recording};
use crate::catalog::{ACTIONS, Action, TOOLS};
use crate::hotkeys::{HotkeyState, Registrar};
use crate::registry::ModuleState;
use crate::shell::{Owner, ShellAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowState {
    Idle,
    Recording,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) keys: Vec<&'static str>,
    pub(crate) state: RowState,
    pub(crate) error: String,
    pub(crate) status: &'static str,
    pub(crate) shown: bool,
}

const IN_USE: &str = "In use";

fn labels(hotkey: Option<Hotkey>) -> Vec<&'static str> {
    hotkey.map(Hotkey::labels).unwrap_or_default()
}

impl<R: Registrar> Controller<R> {
    pub(crate) fn row(&self, index: usize) -> Row {
        let action = &ACTIONS[index];
        let wanted = (action.get)(self.settings());
        let on = action.enabled(self.settings());
        let problem = on.then(|| self.problem(action)).flatten();
        let failed = matches!(action.owner, Owner::Tool(module)
            if self.registry.state(module) == ModuleState::Failed);
        let works = on && !failed;
        let status = match (works, &problem, wanted) {
            (false, ..) => "Tool off",
            (true, Some(_), _) => IN_USE,
            (true, None, None) => "Not set",
            (true, None, Some(_)) => "OK",
        };
        let mut row = Row {
            keys: labels(wanted),
            state: if problem.is_some() {
                RowState::Error
            } else {
                RowState::Idle
            },
            error: problem.unwrap_or_default(),
            status,
            shown: self.matches(action, status),
        };
        match self.recording() {
            Recording::Active {
                index: at,
                held,
                hint,
                ..
            } if *at == index => {
                row.keys.clone_from(held);
                row.state = RowState::Recording;
                row.error = hint.clone().unwrap_or_default();
                row.shown = true;
            }
            Recording::Refused { index: at, message } if *at == index => {
                row.state = RowState::Error;
                row.error.clone_from(message);
                row.shown = true;
            }
            _ => {}
        }
        row
    }

    /// Why the wanted hotkey of an action does not work.
    fn problem(&self, action: &Action) -> Option<String> {
        match self.hotkeys.state(action.id)? {
            HotkeyState::Active(_) | HotkeyState::NotSet => None,
            HotkeyState::Taken(wanted) => Some(format!("{wanted} is in use. Choose another.")),
            HotkeyState::Fallback { wanted, fallback } => {
                Some(format!("{wanted} is in use. Using {fallback} for now."))
            }
            HotkeyState::Duplicate { wanted, other } => {
                Some(format!("{wanted} is used by {other}. Choose another."))
            }
        }
    }

    fn matches(&self, action: &Action, status: &str) -> bool {
        if self.attention_only() && status != IN_USE {
            return false;
        }
        let keys = (action.get)(self.settings())
            .map(|hotkey| hotkey.to_string())
            .unwrap_or_default();
        let text = format!("{} {} {keys}", action.label, action.owner.name());
        contains_folded(&text, self.search().trim())
    }

    /// The keys shown for a tool on the Overview: those of its main action that work, or
    /// else why there are none.
    pub(crate) fn main_keys(&self, module: ModuleId) -> (Vec<&'static str>, &'static str) {
        let main = ACTIONS
            .iter()
            .find(|action| action.owner == Owner::Tool(module));
        let Some(action) = main else {
            return (Vec::new(), "Not set");
        };
        if self.registry.state(module) == ModuleState::Failed {
            return (Vec::new(), "");
        }
        match self.hotkeys.state(action.id) {
            Some(HotkeyState::Fallback { fallback, .. }) => (fallback.labels(), ""),
            Some(HotkeyState::Taken(_) | HotkeyState::Duplicate { .. }) => (Vec::new(), IN_USE),
            _ => (labels((action.get)(self.settings())), "Not set"),
        }
    }

    /// The main shortcut text shown in the sidebar for a tool: only what is registered now.
    pub(crate) fn main_shortcut(&self, module: ModuleId) -> String {
        if !self.settings().is_enabled(module) || self.registry.state(module) == ModuleState::Failed
        {
            return String::new();
        }
        ACTIONS
            .iter()
            .find(|action| action.owner == Owner::Tool(module))
            .and_then(|action| self.registered(action.id))
            .map(|hotkey| hotkey.to_string())
            .unwrap_or_default()
    }

    /// The keys shown for a shell feature on the Overview.
    pub(crate) fn shell_main_keys(&self, shell: ShellAction) -> (Vec<&'static str>, &'static str) {
        let Some(action) = ACTIONS
            .iter()
            .find(|action| action.owner == Owner::Shell(shell))
        else {
            return (Vec::new(), "Not set");
        };
        match self.hotkeys.state(action.id) {
            Some(HotkeyState::Fallback { fallback, .. }) => (fallback.labels(), ""),
            Some(HotkeyState::Taken(_) | HotkeyState::Duplicate { .. }) => (Vec::new(), IN_USE),
            _ => (labels((action.get)(self.settings())), "Not set"),
        }
    }

    /// The really registered shortcut shown for Open TinyToys in the Overview title row:
    /// never shows an unregistered setting.
    pub(crate) fn open_window_keys(&self) -> (Vec<&'static str>, &'static str) {
        match self.hotkeys.state(ShellAction::OpenWindow.id()) {
            Some(HotkeyState::Active(hotkey)) => (hotkey.labels(), ""),
            Some(HotkeyState::Fallback { fallback, .. }) => (fallback.labels(), ""),
            Some(HotkeyState::Taken(_) | HotkeyState::Duplicate { .. }) => (Vec::new(), IN_USE),
            Some(HotkeyState::NotSet) | None => (Vec::new(), "Not set"),
        }
    }

    /// The registered shortcut text shown in the sidebar for a shell feature.
    pub(crate) fn shell_shortcut(&self, shell: ShellAction) -> String {
        if !shell.enabled(self.settings()) {
            return String::new();
        }
        self.registered(shell.id())
            .map(|hotkey| hotkey.to_string())
            .unwrap_or_default()
    }

    pub(crate) fn shell_status(&self, shell: ShellAction) -> &'static str {
        if shell.enabled(self.settings()) {
            "Ready"
        } else {
            "Off. Shortcut released."
        }
    }

    pub(crate) fn tool_status(&mut self, module: ModuleId) -> String {
        if !self.settings().is_enabled(module) {
            return "Off. Shortcuts released.".to_owned();
        }
        if self.registry.state(module) == ModuleState::Failed {
            return "Stopped after an error".to_owned();
        }
        self.registry.status(module).unwrap_or_default()
    }

    /// The Overview message and the position in [`TOOLS`] of the tool it is about; the
    /// position after the last tool stands for Quick Access, whose page comes next.
    pub(crate) fn attention(&self) -> Option<(String, usize)> {
        let position = |module| TOOLS.iter().position(|tool| *tool == module);
        let failed = TOOLS
            .into_iter()
            .find(|tool| self.registry.state(*tool) == ModuleState::Failed);
        if let Some(tool) = failed {
            let text = format!("{} stopped after an error.", tool.display_name());
            return Some((text, position(tool)?));
        }
        let mut broken = ACTIONS
            .iter()
            .filter(|action| action.enabled(self.settings()))
            .filter_map(|action| Some((action, self.problem(action)?)));
        let (action, problem) = broken.next()?;
        let more = match broken.count() {
            0 => String::new(),
            count => format!(" {count} more in Shortcuts."),
        };
        let text = format!("{}: {problem}{more}", action.label);
        let page = match action.owner {
            Owner::Tool(module) => position(module)?,
            Owner::Shell(ShellAction::QuickAccess) => TOOLS.len(),
            Owner::Shell(ShellAction::WindowSwitcher) => TOOLS.len() + 1,
            Owner::Shell(ShellAction::OpenWindow) => TOOLS.len() + 2,
        };
        Some((text, page))
    }
}
