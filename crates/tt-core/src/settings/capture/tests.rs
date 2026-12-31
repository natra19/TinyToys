use std::fs;
use std::time::SystemTime;

use super::*;
use crate::settings::{Settings, SettingsStore, SettingsWarning};

fn load(text: &str) -> (tempfile::TempDir, SettingsStore, Settings, Vec<String>) {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("settings.toml");
    fs::write(&path, text).expect("write");
    let store = SettingsStore::new(path);
    let loaded = store.load(SystemTime::UNIX_EPOCH).expect("load");
    let keys = loaded
        .warnings
        .into_iter()
        .map(|warning| match warning {
            SettingsWarning::InvalidValue { key } => key,
            SettingsWarning::InvalidFile { .. } => "file".to_owned(),
            SettingsWarning::ShiftInSwitcherHotkey => "shift".to_owned(),
        })
        .collect();
    (folder, store, loaded.settings, keys)
}

#[test]
fn an_old_file_loads_with_the_defaults_and_gains_the_table() {
    let (_folder, store, settings, warnings) = load("[awake]\nenabled = false\n");
    assert_eq!(settings.screen_capture, ScreenCapture::default());
    assert!(!settings.awake.enabled && warnings.is_empty());
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.screen_capture, ScreenCapture::default());
    assert!(!again.settings.awake.enabled && again.warnings.is_empty());
}

#[test]
fn chosen_values_round_trip() {
    let (_folder, store, mut settings, _) = load("");
    settings.screen_capture = ScreenCapture {
        enabled: false,
        capture_hotkey: None,
        repeat_hotkey: Some("Ctrl+Alt+1".parse().expect("hotkey")),
        card_hotkey: Some("Ctrl+Alt+2".parse().expect("hotkey")),
        use_windows_keys: false,
        capture_window_hotkey: Some("Ctrl+Alt+3".parse().expect("hotkey")),
        show_card: false,
        auto_save: true,
        screenshots_folder: r"D:\Shots".to_owned(),
        ocr_language: "vi".to_owned(),
        record_hotkey: None,
        recordings_folder: r"D:\Clips".to_owned(),
        record_format: RecordFormat::Gif,
        frame_rate: FrameRate::Sixty,
        record_system_audio: false,
        record_microphone: true,
        record_clicks: false,
        record_countdown: Countdown::None,
    };
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.screen_capture, settings.screen_capture);
    assert!(again.warnings.is_empty());
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    for (key, value) in [
        ("capture_hotkey", "\"Shift+A\""),
        ("record_format", "\"webm\""),
        ("frame_rate", "25"),
        ("record_countdown", "1"),
        ("screenshots_folder", "3"),
    ] {
        let text = format!("[screen_capture]\nauto_save = true\n{key} = {value}\n");
        let (_folder, _store, settings, warnings) = load(&text);
        assert_eq!(warnings, [format!("screen_capture.{key}")]);
        let expected = ScreenCapture {
            auto_save: true,
            ..ScreenCapture::default()
        };
        assert_eq!(settings.screen_capture, expected, "{key}");
    }
}

#[test]
fn fallback_hotkeys_match_the_specs() {
    assert_eq!(
        ScreenCapture::capture_hotkey_fallback().to_string(),
        "Ctrl+Alt+Z"
    );
    assert_eq!(
        ScreenCapture::record_hotkey_fallback().to_string(),
        "Ctrl+Alt+E"
    );
}
