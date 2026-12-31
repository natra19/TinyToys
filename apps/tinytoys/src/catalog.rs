//! Every shortcut of every tool and of the app shell: its id, label and settings key. One place, so that the pages,
//! the Shortcuts table and the editor also work while a tool is off.

use tt_core::settings::{
    AdvancedCopy, AlwaysOnTop, ColorPicker, General, Overlay, Performance, QuickAccess,
    ScreenCapture, Settings, WindowSwitcher,
};
use tt_core::{Hotkey, HotkeyBinding, ModuleId};

use crate::shell::{Owner, ShellAction};

/// The order of the sidebar, the Overview and the tool pages: the groups of the sidebar, one
/// after another. The pages in `ui/pages` find their tool by this position.
pub(crate) const TOOLS: [ModuleId; 10] = [
    ModuleId::ScreenCapture,
    ModuleId::ColorPicker,
    ModuleId::AdvancedCopy,
    ModuleId::DeskNotes,
    ModuleId::AlwaysOnTop,
    ModuleId::Awake,
    ModuleId::Performance,
    ModuleId::CompareFormat,
    ModuleId::Converter,
    ModuleId::HttpClient,
];

/// The sidebar heading a tool is under.
pub(crate) const fn group(module: ModuleId) -> &'static str {
    match module {
        ModuleId::ScreenCapture | ModuleId::ColorPicker => "Capture",
        ModuleId::AdvancedCopy | ModuleId::DeskNotes => "Clipboard & notes",
        ModuleId::AlwaysOnTop | ModuleId::Awake | ModuleId::Performance => "Desktop",
        ModuleId::CompareFormat | ModuleId::Converter | ModuleId::HttpClient => "Developer",
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Action {
    pub(crate) owner: Owner,
    /// Unique across tools: passed to `Module::on_action` and used in accessible ids.
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    /// Behind the "More" disclosure of the tool page.
    pub(crate) extra: bool,
    pub(crate) get: fn(&Settings) -> Option<Hotkey>,
    pub(crate) set: fn(&mut Settings, Option<Hotkey>),
    fallback: Option<fn() -> Hotkey>,
}

impl Action {
    /// Whether the tool or feature behind the action is switched on.
    pub(crate) fn enabled(&self, settings: &Settings) -> bool {
        match self.owner {
            Owner::Tool(module) => settings.is_enabled(module),
            Owner::Shell(action) => action.enabled(settings),
        }
    }

    pub(crate) fn default_hotkey(&self) -> Option<Hotkey> {
        (self.get)(&Settings::default())
    }

    pub(crate) fn binding(&self, settings: &Settings) -> HotkeyBinding {
        let binding = HotkeyBinding::new(self.id, self.label, (self.get)(settings));
        match self.fallback {
            Some(fallback) => binding.with_fallback(self.default_hotkey(), fallback()),
            None => binding,
        }
    }
}

macro_rules! action {
    ($module:ident, $id:literal, $label:literal, $table:ident . $field:ident) => {
        action!($module, $id, $label, $table.$field, false, None)
    };
    ($module:ident, $id:literal, $label:literal, $table:ident . $field:ident, $extra:expr, $fallback:expr) => {
        Action {
            owner: Owner::Tool(ModuleId::$module),
            id: $id,
            label: $label,
            extra: $extra,
            get: |settings| settings.$table.$field,
            set: |settings, hotkey| settings.$table.$field = hotkey,
            fallback: $fallback,
        }
    };
}

/// The tool actions in the order of [`TOOLS`], then the shell's.
const fn grouped() -> [Action; ALL_ACTIONS.len()] {
    let mut out = [ALL_ACTIONS[0]; ALL_ACTIONS.len()];
    let (mut tool, mut next) = (0, 0);
    // one more round than there are tools: what belongs to the shell
    while tool <= TOOLS.len() {
        let mut at = 0;
        while at < ALL_ACTIONS.len() {
            let here = match ALL_ACTIONS[at].owner {
                Owner::Tool(module) => tool < TOOLS.len() && module as u8 == TOOLS[tool] as u8,
                Owner::Shell(_) => tool == TOOLS.len(),
            };
            if here {
                out[next] = ALL_ACTIONS[at];
                next += 1;
            }
            at += 1;
        }
        tool += 1;
    }
    out
}

const GROUPED: [Action; ALL_ACTIONS.len()] = grouped();

/// Grouped by tool in the order of [`TOOLS`]; the first action of a tool is its main one. The
/// shell comes last, so that a tool keeps a hotkey both ask for.
pub(crate) const ACTIONS: &[Action] = &GROUPED;

const ALL_ACTIONS: &[Action] = &[
    action!(
        AdvancedCopy,
        "paste-popup",
        "Open paste menu",
        advanced_copy.popup_hotkey,
        false,
        Some(AdvancedCopy::popup_hotkey_fallback)
    ),
    action!(
        AdvancedCopy,
        "paste-plain",
        "Paste as plain text",
        advanced_copy.plain_text_hotkey
    ),
    action!(
        AdvancedCopy,
        "append-copy",
        "Append copy",
        advanced_copy.append_copy_hotkey
    ),
    action!(
        AdvancedCopy,
        "copy-no-line-breaks",
        "Copy without line breaks",
        advanced_copy.copy_no_line_breaks_hotkey
    ),
    action!(
        AdvancedCopy,
        "paste-markdown",
        "Paste as Markdown",
        advanced_copy.markdown_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "paste-json",
        "Paste as JSON",
        advanced_copy.json_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "paste-no-line-breaks",
        "Paste without line breaks",
        advanced_copy.no_line_breaks_paste_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "paste-txt-file",
        "Paste as .txt file",
        advanced_copy.txt_file_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "paste-html-file",
        "Paste as .html file",
        advanced_copy.html_file_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "paste-png-file",
        "Paste as .png file",
        advanced_copy.png_file_hotkey,
        true,
        None
    ),
    action!(
        AdvancedCopy,
        "clear-collection",
        "Clear collection",
        advanced_copy.clear_collection_hotkey,
        true,
        None
    ),
    action!(
        AlwaysOnTop,
        "pin-toggle",
        "Pin or unpin the focused window",
        always_on_top.toggle_hotkey,
        false,
        Some(AlwaysOnTop::toggle_hotkey_fallback)
    ),
    action!(
        ColorPicker,
        "pick-color",
        "Pick a color",
        color_picker.pick_hotkey,
        false,
        Some(ColorPicker::pick_hotkey_fallback)
    ),
    action!(
        Awake,
        "awake-toggle",
        "Turn Awake on or off",
        awake.toggle_hotkey
    ),
    action!(
        DeskNotes,
        "new-note",
        "New note",
        desk_notes.new_note_hotkey
    ),
    action!(
        DeskNotes,
        "note-from-clipboard",
        "Note from clipboard",
        desk_notes.clipboard_note_hotkey
    ),
    action!(
        DeskNotes,
        "toggle-notes",
        "Hide or show all notes",
        desk_notes.toggle_all_hotkey
    ),
    action!(
        DeskNotes,
        "new-checklist",
        "New checklist",
        desk_notes.new_checklist_hotkey
    ),
    action!(
        DeskNotes,
        "all-notes",
        "All notes",
        desk_notes.all_notes_hotkey
    ),
    action!(
        Converter,
        "open-converter",
        "Open Converter",
        converter.open_hotkey
    ),
    action!(
        CompareFormat,
        "open-compare-format",
        "Open Compare & Format",
        compare_format.open_hotkey
    ),
    action!(
        Performance,
        "open-performance",
        "Open Performance",
        performance.open_hotkey,
        false,
        Some(Performance::open_hotkey_fallback)
    ),
    Action {
        owner: Owner::Tool(ModuleId::Performance),
        id: performance::TOGGLE_OVERLAY,
        label: "Show or hide overlay",
        extra: false,
        get: |settings| settings.performance.overlay.toggle_hotkey,
        set: |settings, hotkey| settings.performance.overlay.toggle_hotkey = hotkey,
        fallback: Some(Overlay::toggle_hotkey_fallback),
    },
    Action {
        owner: Owner::Tool(ModuleId::ScreenCapture),
        id: screen_capture::CAPTURE,
        label: "Capture",
        extra: false,
        get: |settings| settings.screen_capture.capture_hotkey,
        set: |settings, hotkey| settings.screen_capture.capture_hotkey = hotkey,
        fallback: Some(ScreenCapture::capture_hotkey_fallback),
    },
    Action {
        owner: Owner::Tool(ModuleId::ScreenCapture),
        id: screen_capture::RECORD,
        label: "Record or stop",
        extra: false,
        get: |settings| settings.screen_capture.record_hotkey,
        set: |settings, hotkey| settings.screen_capture.record_hotkey = hotkey,
        fallback: Some(ScreenCapture::record_hotkey_fallback),
    },
    Action {
        owner: Owner::Tool(ModuleId::ScreenCapture),
        id: screen_capture::CAPTURE_WINDOW,
        label: "Capture active window",
        extra: false,
        get: |settings| settings.screen_capture.capture_window_hotkey,
        set: |settings, hotkey| settings.screen_capture.capture_window_hotkey = hotkey,
        fallback: None,
    },
    Action {
        owner: Owner::Tool(ModuleId::ScreenCapture),
        id: screen_capture::CAPTURE_LAST_REGION,
        label: "Capture the last region again",
        extra: false,
        get: |settings| settings.screen_capture.repeat_hotkey,
        set: |settings, hotkey| settings.screen_capture.repeat_hotkey = hotkey,
        fallback: None,
    },
    Action {
        owner: Owner::Tool(ModuleId::ScreenCapture),
        id: screen_capture::OPEN_CARD,
        label: "Open the last capture card",
        extra: false,
        get: |settings| settings.screen_capture.card_hotkey,
        set: |settings, hotkey| settings.screen_capture.card_hotkey = hotkey,
        fallback: None,
    },
    Action {
        owner: Owner::Tool(ModuleId::HttpClient),
        id: http_client::OPEN,
        label: "Open HTTP Client",
        extra: false,
        get: |settings| settings.http_client.open_hotkey,
        set: |settings, hotkey| settings.http_client.open_hotkey = hotkey,
        fallback: None,
    },
    Action {
        owner: Owner::Shell(ShellAction::QuickAccess),
        id: "open-quick-access",
        label: "Open Quick Access",
        extra: false,
        get: |settings| settings.quick_access.open_hotkey,
        set: |settings, hotkey| settings.quick_access.open_hotkey = hotkey,
        fallback: Some(QuickAccess::open_hotkey_fallback),
    },
    Action {
        owner: Owner::Shell(ShellAction::WindowSwitcher),
        id: "open-window-switcher",
        label: "Open Quick Switch",
        extra: false,
        get: |settings| settings.window_switcher.open_hotkey,
        set: |settings, hotkey| settings.window_switcher.open_hotkey = hotkey,
        fallback: Some(WindowSwitcher::open_hotkey_fallback),
    },
    Action {
        owner: Owner::Shell(ShellAction::OpenWindow),
        id: "open-tinytoys",
        label: "Open TinyToys",
        extra: false,
        get: |settings| settings.general.open_hotkey,
        set: |settings, hotkey| settings.general.open_hotkey = hotkey,
        fallback: Some(General::open_hotkey_fallback),
    },
];

pub(crate) fn bindings(module: ModuleId, settings: &Settings) -> Vec<HotkeyBinding> {
    ACTIONS
        .iter()
        .filter(|action| action.owner == Owner::Tool(module))
        .map(|action| action.binding(settings))
        .collect()
}

/// The bindings of the shell features that are on, each under its own owner.
pub(crate) fn shell_bindings(settings: &Settings) -> Vec<(Owner, Vec<HotkeyBinding>)> {
    ACTIONS
        .iter()
        .filter(|action| matches!(action.owner, Owner::Shell(_)) && action.enabled(settings))
        .map(|action| (action.owner, vec![action.binding(settings)]))
        .collect()
}

pub(crate) fn index_of(id: &str) -> Option<usize> {
    ACTIONS.iter().position(|action| action.id == id)
}

/// Stable name used in accessible ids, for example `advanced-copy`.
pub(crate) fn slug(module: ModuleId) -> String {
    module.id().replace('_', "-")
}

#[cfg(test)]
mod tests;
