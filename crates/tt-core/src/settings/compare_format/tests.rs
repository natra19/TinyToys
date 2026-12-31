use std::fs;
use std::time::SystemTime;

use super::*;
use crate::ModuleId;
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
fn an_old_file_loads_unchanged_with_the_spec_defaults() {
    let (_folder, store, settings, warnings) = load("[awake]\nenabled = false\n");
    assert_eq!(settings.compare_format, CompareFormat::default());
    assert!(!settings.awake.enabled && warnings.is_empty());
    assert!(settings.is_enabled(ModuleId::CompareFormat));
    store.save(&settings).expect("save");
    let saved: toml::Table = fs::read_to_string(store.path())
        .expect("read")
        .parse()
        .expect("toml");
    let expected: toml::Table = r#"
        enabled = true
        open_hotkey = ""
        tab = "format"
        indent = "2"
        output_view = "text"
        diff_view = "side-by-side"
        whitespace = "keep"
        ignore_case = false
        ignore_line_endings = true
        collapse_unchanged = true
        window_width = 1000
        window_height = 680
    "#
    .parse()
    .expect("toml");
    assert_eq!(saved["compare_format"].as_table(), Some(&expected));
}

#[test]
fn chosen_values_round_trip() {
    let (_folder, store, mut settings, _) = load("");
    settings.compare_format = CompareFormat {
        enabled: false,
        open_hotkey: Some("Ctrl+Alt+F".parse().expect("hotkey")),
        tab: CompareTab::Compare,
        indent: Indent::Tab,
        output_view: OutputView::Tree,
        diff_view: DiffView::Unified,
        whitespace: Whitespace::All,
        ignore_case: true,
        ignore_line_endings: false,
        collapse_unchanged: false,
        window_width: 720,
        window_height: 480,
    };
    store.save(&settings).expect("save");
    let again = store.load(SystemTime::UNIX_EPOCH).expect("load");
    assert_eq!(again.settings.compare_format, settings.compare_format);
    assert!(again.warnings.is_empty());
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    let (_folder, _, settings, mut warnings) = load(
        "[compare_format]\nindent = 4\ntab = \"compare\"\nwindow_width = 719\n\
         window_height = 70000\nwhitespace = \"none\"\nopen_hotkey = \"V\"\n",
    );
    assert_eq!(
        settings.compare_format,
        CompareFormat {
            tab: CompareTab::Compare,
            ..CompareFormat::default()
        }
    );
    warnings.sort();
    assert_eq!(
        warnings,
        [
            "indent",
            "open_hotkey",
            "whitespace",
            "window_height",
            "window_width"
        ]
        .map(|key| format!("compare_format.{key}"))
    );
}
