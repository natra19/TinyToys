//! Copies the controller's state into a settings window.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_core::ModuleId;

use crate::catalog::{ACTIONS, Action, TOOLS, group, slug};
use crate::controller::{Controller, Row, RowState};
use crate::hotkeys::Registrar;
use crate::registry::ModuleState;
use crate::shell::{Owner, ShellAction};
use crate::ui::{
    AppState, MainWindow, ShellFeatureState, ShortcutRow, ShortcutState, Tool, ToolGroup, ToolState,
};

const SHELL_FEATURES: [ShellAction; 2] = [ShellAction::QuickAccess, ShellAction::WindowSwitcher];

/// The models of one window. Rows are updated in place so that a focused editor survives.
pub(crate) struct View {
    tools: Rc<VecModel<ToolState>>,
    shell_features: Rc<VecModel<ShellFeatureState>>,
    rows: Vec<Rc<VecModel<ShortcutRow>>>,
    /// The shell rows of the Shortcuts page (Quick Access, Quick Switch).
    shell: Rc<VecModel<ShortcutRow>>,
}

fn hue(module: ModuleId) -> Tool {
    match module {
        ModuleId::AdvancedCopy => Tool::Copy,
        ModuleId::DeskNotes => Tool::Notes,
        ModuleId::AlwaysOnTop => Tool::Pin,
        ModuleId::ColorPicker => Tool::Color,
        ModuleId::Awake => Tool::Awake,
        ModuleId::Converter => Tool::Converter,
        ModuleId::CompareFormat => Tool::Compare,
        ModuleId::Performance => Tool::Performance,
        ModuleId::ScreenCapture => Tool::Capture,
        ModuleId::HttpClient => Tool::Http,
    }
}

fn keys(labels: &[&str]) -> ModelRc<SharedString> {
    let labels: Vec<SharedString> = labels.iter().map(|label| (*label).into()).collect();
    ModelRc::new(VecModel::from(labels))
}

fn same_keys(model: &ModelRc<SharedString>, labels: &[&str]) -> bool {
    model.row_count() == labels.len() && model.iter().zip(labels).all(|(a, b)| a == *b)
}

fn shortcut_row(index: usize, row: &Row) -> ShortcutRow {
    let action = &ACTIONS[index];
    ShortcutRow {
        action: action.id.into(),
        label: action.label.into(),
        keys: keys(&row.keys),
        state: match row.state {
            RowState::Idle => ShortcutState::Idle,
            RowState::Recording => ShortcutState::Recording,
            RowState::Error => ShortcutState::Error,
        },
        error: row.error.as_str().into(),
        status: row.status.into(),
        extra: action.extra,
        shown: row.shown,
    }
}

impl View {
    pub(crate) fn new<R: Registrar>(window: &MainWindow, controller: &mut Controller<R>) -> Self {
        let rows: Vec<Rc<VecModel<ShortcutRow>>> = TOOLS
            .into_iter()
            .map(|module| models(controller, |action| action.owner == Owner::Tool(module)))
            .collect();
        let shell = models(controller, of_shell);
        let tools: Vec<ToolState> = TOOLS
            .into_iter()
            .zip(&rows)
            .map(|(module, rows)| tool_state(controller, module, rows))
            .collect();
        let shell_features: Vec<ShellFeatureState> = SHELL_FEATURES
            .into_iter()
            .map(|action| shell_feature_state(controller, action))
            .collect();
        let view = Self {
            tools: Rc::new(VecModel::from(tools)),
            shell_features: Rc::new(VecModel::from(shell_features)),
            rows,
            shell,
        };
        let state = window.global::<AppState>();
        state.set_shell_rows(ModelRc::from(view.shell.clone()));
        state.set_shell_features(ModelRc::from(view.shell_features.clone()));
        state.set_tools(ModelRc::from(view.tools.clone()));
        state.set_groups(ModelRc::new(VecModel::from(tool_groups(&TOOLS))));
        state.set_version(env!("CARGO_PKG_VERSION").into());
        view.refresh(window, controller);
        view
    }

    /// The status line of one tool only.
    pub(crate) fn refresh_status<R: Registrar>(
        &self,
        controller: &mut Controller<R>,
        module: ModuleId,
    ) {
        let Some(position) = TOOLS.iter().position(|tool| *tool == module) else {
            return;
        };
        let status = SharedString::from(controller.tool_status(module));
        if let Some(mut tool) = self.tools.row_data(position)
            && tool.status != status
        {
            tool.status = status;
            self.tools.set_row_data(position, tool);
        }
    }

    pub(crate) fn refresh<R: Registrar>(
        &self,
        window: &MainWindow,
        controller: &mut Controller<R>,
    ) {
        for (position, module) in TOOLS.into_iter().enumerate() {
            let rows = &self.rows[position];
            refresh_rows(
                rows,
                |action| action.owner == Owner::Tool(module),
                controller,
            );
            let next = tool_state(controller, module, rows);
            if let Some(old) = self.tools.row_data(position)
                && !same_tool(&old, &next)
            {
                self.tools.set_row_data(position, next);
            }
        }
        for (position, action) in SHELL_FEATURES.into_iter().enumerate() {
            let next = shell_feature_state(controller, action);
            if let Some(old) = self.shell_features.row_data(position)
                && !same_shell_feature(&old, &next)
            {
                self.shell_features.set_row_data(position, next);
            }
        }
        let state = window.global::<AppState>();
        let (attention, tool) = controller.attention().unwrap_or_default();
        state.set_attention(attention.into());
        state.set_attention_tool(i32::try_from(tool).unwrap_or_default());
        state.set_save_error(controller.prefs.error().unwrap_or_default().into());
        state.set_search(controller.search().into());
        state.set_attention_only(controller.attention_only());
        refresh_rows(&self.shell, of_shell, controller);
        let (open_keys, open_note) = controller.open_window_keys();
        if !same_keys(&state.get_open_hotkey_keys(), &open_keys) {
            state.set_open_hotkey_keys(keys(&open_keys));
        }
        if state.get_open_hotkey_note() != open_note {
            state.set_open_hotkey_note(open_note.into());
        }
        let shell_shown = self.shell.iter().any(|row| row.shown);
        state.set_shell_any_shown(shell_shown);
        let nothing = !shell_shown
            && self
                .rows
                .iter()
                .all(|rows| rows.iter().all(|row| !row.shown));
        state.set_nothing_found(nothing);
        let general = &controller.settings().general;
        state.set_theme(general.theme as i32);
        state.set_start_with_windows(general.start_with_windows);
        state.set_play_sounds(general.play_sounds);
        state.set_ask_windows_keys(controller.ask_windows_keys());
        state.set_startup_error(controller.startup_error().unwrap_or_default().into());
    }
}

fn of_shell(action: &Action) -> bool {
    matches!(action.owner, Owner::Shell(_))
}

fn models<R: Registrar>(
    controller: &Controller<R>,
    wanted: impl Fn(&Action) -> bool,
) -> Rc<VecModel<ShortcutRow>> {
    let rows: Vec<ShortcutRow> = ACTIONS
        .iter()
        .enumerate()
        .filter(|(_, action)| wanted(action))
        .map(|(index, _)| shortcut_row(index, &controller.row(index)))
        .collect();
    Rc::new(VecModel::from(rows))
}

fn refresh_rows<R: Registrar>(
    model: &VecModel<ShortcutRow>,
    wanted: impl Fn(&Action) -> bool,
    controller: &Controller<R>,
) {
    let actions = ACTIONS
        .iter()
        .enumerate()
        .filter(|(_, action)| wanted(action));
    for (position, (index, _)) in actions.enumerate() {
        let next = shortcut_row(index, &controller.row(index));
        let Some(old) = model.row_data(position) else {
            continue;
        };
        let labels: Vec<SharedString> = next.keys.iter().collect();
        let labels: Vec<&str> = labels.iter().map(SharedString::as_str).collect();
        let unchanged = same_keys(&old.keys, &labels)
            && old.state == next.state
            && old.error == next.error
            && old.status == next.status
            && old.shown == next.shown;
        if !unchanged {
            model.set_row_data(position, next);
        }
    }
}

fn tool_state<R: Registrar>(
    controller: &mut Controller<R>,
    module: ModuleId,
    rows: &Rc<VecModel<ShortcutRow>>,
) -> ToolState {
    let (main_keys, main_note) = controller.main_keys(module);
    let shortcut = controller.main_shortcut(module);
    let (heading, headings) = sidebar_heading(module);
    ToolState {
        group: heading.into(),
        group_name: group(module).into(),
        headings,
        slug: slug(module).into(),
        name: module.display_name().into(),
        hue: hue(module),
        on: controller.settings().is_enabled(module),
        failed: controller.registry.state(module) == ModuleState::Failed,
        status: controller.tool_status(module).into(),
        main_keys: keys(&main_keys),
        main_note: main_note.into(),
        shortcut: shortcut.into(),
        rows: ModelRc::from(rows.clone()),
        any_shown: rows.iter().any(|row| row.shown),
    }
}

fn shell_feature_state<R: Registrar>(
    controller: &Controller<R>,
    action: ShellAction,
) -> ShellFeatureState {
    let (main_keys, main_note) = controller.shell_main_keys(action);
    ShellFeatureState {
        slug: action.slug().into(),
        name: action.name().into(),
        on: action.enabled(controller.settings()),
        status: controller.shell_status(action).into(),
        main_keys: keys(&main_keys),
        main_note: main_note.into(),
        shortcut: controller.shell_shortcut(action).into(),
    }
}

fn same_shell_feature(old: &ShellFeatureState, next: &ShellFeatureState) -> bool {
    let labels: Vec<SharedString> = next.main_keys.iter().collect();
    let labels: Vec<&str> = labels.iter().map(SharedString::as_str).collect();
    old.on == next.on
        && old.status == next.status
        && old.main_note == next.main_note
        && old.shortcut == next.shortcut
        && same_keys(&old.main_keys, &labels)
}

/// The groups of a slice of tools in order, using the same names as the sidebar.
pub(crate) fn tool_groups(modules: &[ModuleId]) -> Vec<ToolGroup> {
    let mut out: Vec<ToolGroup> = Vec::new();
    for (index, module) in modules.iter().enumerate() {
        let name = group(*module);
        if let Some(last) = out.last_mut()
            && last.name == name
        {
            last.count += 1;
        } else {
            out.push(ToolGroup {
                name: name.into(),
                start: i32::try_from(index).unwrap_or_default(),
                count: 1,
            });
        }
    }
    out
}

/// The heading a tool opens in the sidebar (empty when it opens none), and how many
/// headings are at or above the tool.
pub(crate) fn sidebar_heading(module: ModuleId) -> (&'static str, i32) {
    let (mut last, mut headings) = ("", 0);
    for tool in TOOLS {
        let starts = group(tool) != last;
        last = group(tool);
        headings += i32::from(starts);
        if tool == module {
            return (if starts { last } else { "" }, headings);
        }
    }
    ("", headings)
}

fn same_tool(old: &ToolState, next: &ToolState) -> bool {
    let labels: Vec<SharedString> = next.main_keys.iter().collect();
    let labels: Vec<&str> = labels.iter().map(SharedString::as_str).collect();
    old.on == next.on
        && old.failed == next.failed
        && old.status == next.status
        && old.main_note == next.main_note
        && old.shortcut == next.shortcut
        && old.any_shown == next.any_shown
        && same_keys(&old.main_keys, &labels)
}

#[cfg(test)]
mod tests;
