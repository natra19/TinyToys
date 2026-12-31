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
    // An existing file without `windows_keys_asked` keeps the old default of `use_windows_keys`.
    let migrated = ScreenCapture {
        use_windows_keys: true,
        windows_keys_asked: true,
        ..ScreenCapture::default()
    };
    assert_eq!(settings.screen_capture, migrated);
    assert!(!settings.awake.enabled && warnings.is_empty());
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.screen_capture, migrated);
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
        use_windows_keys: true,
        windows_keys_asked: true,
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
            use_windows_keys: true,
            windows_keys_asked: true,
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

#[test]
fn windows_keys_prompt_state_across_fresh_existing_invalid_and_round_trips() {
    // Missing file: keys off, unanswered.
    let folder = tempfile::tempdir().expect("temp folder");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    let loaded = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert!(!loaded.settings.screen_capture.use_windows_keys);
    assert!(!loaded.settings.screen_capture.windows_keys_asked);
    assert!(loaded.warnings.is_empty());

    // Saving a fresh file for another reason keeps it unanswered on reload.
    let mut changed = loaded.settings;
    changed.general.play_sounds = false;
    store.save(&changed).expect("save");
    let reloaded = store.load(SystemTime::UNIX_EPOCH).expect("reload");
    assert!(!reloaded.settings.screen_capture.use_windows_keys);
    assert!(!reloaded.settings.screen_capture.windows_keys_asked);
    assert!(!reloaded.settings.general.play_sounds);

    // Round trip after answering yes.
    let mut answered = reloaded.settings;
    answered.screen_capture.use_windows_keys = true;
    answered.screen_capture.windows_keys_asked = true;
    store.save(&answered).expect("save yes");
    let after_yes = store.load(SystemTime::UNIX_EPOCH).expect("reload yes");
    assert!(after_yes.settings.screen_capture.use_windows_keys);
    assert!(after_yes.settings.screen_capture.windows_keys_asked);

    // Round trip after answering no.
    let mut answered_no = after_yes.settings;
    answered_no.screen_capture.use_windows_keys = false;
    answered_no.screen_capture.windows_keys_asked = true;
    store.save(&answered_no).expect("save no");
    let after_no = store.load(SystemTime::UNIX_EPOCH).expect("reload no");
    assert!(!after_no.settings.screen_capture.use_windows_keys);
    assert!(after_no.settings.screen_capture.windows_keys_asked);

    // Empty and comment-only files stay unanswered with keys off.
    for text in ["", "   \n# comment only\n"] {
        let (_folder, _store, settings, warnings) = load(text);
        assert!(!settings.screen_capture.use_windows_keys, "{text:?}");
        assert!(!settings.screen_capture.windows_keys_asked, "{text:?}");
        assert!(warnings.is_empty());
    }

    // Invalid TOML file is backed up and replaced by defaults (unanswered, keys off).
    let (_folder, _store, settings, warnings) = load("[screen_capture\nbroken = =");
    assert!(!settings.screen_capture.use_windows_keys);
    assert!(!settings.screen_capture.windows_keys_asked);
    assert_eq!(warnings, ["file"]);
}
