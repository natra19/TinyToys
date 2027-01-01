//! `settings.toml`: typed tables, lenient loading and atomic saving.

mod capture;
mod compare_format;
mod converter;
mod http_client;
mod load;
mod migrate;
mod performance;
mod shell;
mod store;
mod tables;
mod values;

use crate::ModuleId;

pub use capture::{Countdown, FrameRate, RecordFormat, ScreenCapture};
pub use compare_format::{CompareFormat, CompareTab, DiffView, Indent, OutputView, Whitespace};
pub use converter::{Converter, ConverterTab, Place, TimeMode};
pub use http_client::{HttpClient, ProxyMode};
pub use performance::{
    HistoryDays, Overlay, OverlayAccent, OverlayBackground, OverlayCorner, OverlayGraphStyle,
    OverlayHistorySeconds, OverlayLabels, OverlayLayout, OverlayMonitor, OverlayShow, OverlaySize,
    Performance, PerformanceTab, UpdateSeconds,
};
pub use shell::{QuickAccess, SwitcherLayout, WindowSwitcher};
pub use store::{Loaded, SettingsError, SettingsStore};
pub use tables::{AdvancedCopy, AlwaysOnTop, Awake, ColorPicker, DeskNotes, General};
pub use values::{
    AfterPick, AwakeMode, BorderColor, ColorFormat, NoteColor, Theme, TimeOfDay, ValueError,
};

/// All settings. Keys and tables this version does not know are kept and saved back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub general: General,
    pub advanced_copy: AdvancedCopy,
    pub desk_notes: DeskNotes,
    pub always_on_top: AlwaysOnTop,
    pub color_picker: ColorPicker,
    pub awake: Awake,
    pub converter: Converter,
    pub compare_format: CompareFormat,
    pub performance: Performance,
    pub quick_access: QuickAccess,
    pub window_switcher: WindowSwitcher,
    pub screen_capture: ScreenCapture,
    pub http_client: HttpClient,
    /// The document as loaded, the carrier of unknown keys.
    document: toml::Table,
}

/// Something in the file was not used. Names keys, never values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsWarning {
    /// The key (`table.key`, or `table`) has a wrong type or range; its default is in use.
    InvalidValue { key: String },
    /// `window_switcher.open_hotkey` includes Shift; reported besides `InvalidValue`, so that
    /// the user can be told why.
    ShiftInSwitcherHotkey,
    /// The file was not valid TOML; it was renamed and all defaults are in use.
    InvalidFile { backup: std::path::PathBuf },
}

impl Settings {
    /// Every setting back to its default. Unknown keys and tables stay.
    pub fn reset(&mut self) {
        let document = std::mem::take(&mut self.document);
        // not preferences: they record a change made in Windows or a one-time answer
        let fps_added_by_app = self.performance.fps_added_by_app;
        let windows_keys_asked = self.screen_capture.windows_keys_asked;
        *self = Self {
            document,
            ..Self::default()
        };
        self.performance.fps_added_by_app = fps_added_by_app;
        self.screen_capture.windows_keys_asked = windows_keys_asked;
    }

    pub fn is_enabled(&self, module: ModuleId) -> bool {
        match module {
            ModuleId::AdvancedCopy => self.advanced_copy.enabled,
            ModuleId::DeskNotes => self.desk_notes.enabled,
            ModuleId::AlwaysOnTop => self.always_on_top.enabled,
            ModuleId::ColorPicker => self.color_picker.enabled,
            ModuleId::Awake => self.awake.enabled,
            ModuleId::Converter => self.converter.enabled,
            ModuleId::CompareFormat => self.compare_format.enabled,
            ModuleId::Performance => self.performance.enabled,
            ModuleId::ScreenCapture => self.screen_capture.enabled,
            ModuleId::HttpClient => self.http_client.enabled,
        }
    }

    pub fn set_enabled(&mut self, module: ModuleId, enabled: bool) {
        let flag = match module {
            ModuleId::AdvancedCopy => &mut self.advanced_copy.enabled,
            ModuleId::DeskNotes => &mut self.desk_notes.enabled,
            ModuleId::AlwaysOnTop => &mut self.always_on_top.enabled,
            ModuleId::ColorPicker => &mut self.color_picker.enabled,
            ModuleId::Awake => &mut self.awake.enabled,
            ModuleId::Converter => &mut self.converter.enabled,
            ModuleId::CompareFormat => &mut self.compare_format.enabled,
            ModuleId::Performance => &mut self.performance.enabled,
            ModuleId::ScreenCapture => &mut self.screen_capture.enabled,
            ModuleId::HttpClient => &mut self.http_client.enabled,
        };
        *flag = enabled;
    }
}

#[cfg(test)]
mod tests;
