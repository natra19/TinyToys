use std::time::UNIX_EPOCH;

use tempfile::TempDir;

use crate::settings::{Settings, SettingsStore, SettingsWarning, WindowSwitcher};

fn load(text: &str) -> (TempDir, Settings, Vec<SettingsWarning>) {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("settings.toml");
    std::fs::write(&path, text).expect("written");
    let loaded = SettingsStore::new(path).load(UNIX_EPOCH).expect("loads");
    (folder, loaded.settings, loaded.warnings)
}

fn invalid(key: &str) -> SettingsWarning {
    SettingsWarning::InvalidValue {
        key: key.to_owned(),
    }
}

#[test]
fn defaults_and_fallbacks_are_those_of_the_specs() {
    let settings = Settings::default();
    let open = |hotkey: Option<crate::Hotkey>| hotkey.map(|hotkey| hotkey.to_string());
    assert!(settings.quick_access.enabled && settings.window_switcher.enabled);
    assert!(settings.window_switcher.show_tabs);
    assert!(!settings.window_switcher.use_alt_tab);
    assert_eq!(
        open(settings.quick_access.open_hotkey).as_deref(),
        Some("Alt+Space")
    );
    assert_eq!(
        open(settings.window_switcher.open_hotkey).as_deref(),
        Some("Alt+`")
    );
    assert_eq!(
        crate::settings::QuickAccess::open_hotkey_fallback().to_string(),
        "Ctrl+Alt+Space"
    );
    assert_eq!(
        WindowSwitcher::open_hotkey_fallback().to_string(),
        "Win+Alt+`"
    );
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    let (_folder, settings, warnings) = load(
        "[quick_access]\nenabled = false\nopen_hotkey = \"Q\"\n\
         [window_switcher]\nenabled = \"no\"\nopen_hotkey = \"\"\nuse_alt_tab = true\n",
    );
    assert!(!settings.quick_access.enabled);
    assert_eq!(
        settings.quick_access.open_hotkey,
        Settings::default().quick_access.open_hotkey
    );
    assert!(settings.window_switcher.enabled && settings.window_switcher.use_alt_tab);
    assert_eq!(settings.window_switcher.open_hotkey, None);
    assert_eq!(
        warnings,
        [
            invalid("quick_access.open_hotkey"),
            invalid("window_switcher.enabled")
        ]
    );
}

#[test]
fn a_switcher_hotkey_with_shift_in_the_file_is_refused_and_named() {
    let (folder, settings, warnings) = load("[window_switcher]\nopen_hotkey = \"Alt+Shift+Q\"\n");
    assert_eq!(
        settings.window_switcher,
        WindowSwitcher::default(),
        "the default is in use"
    );
    assert_eq!(
        warnings,
        [
            invalid("window_switcher.open_hotkey"),
            SettingsWarning::ShiftInSwitcherHotkey
        ]
    );
    let kept = folder.path().join("settings.toml.bad-0");
    assert!(kept.exists(), "the user's file is kept");
    // the other hotkeys may use Shift
    let (_folder, settings, warnings) = load("[quick_access]\nopen_hotkey = \"Alt+Shift+Q\"\n");
    assert_eq!(warnings, []);
    assert!(settings.quick_access.open_hotkey.is_some());
}

#[test]
fn both_tables_round_trip_and_keep_unknown_keys() {
    let (folder, mut settings, _) = load("[quick_access]\nlater = 1\n");
    settings.quick_access.enabled = false;
    settings.window_switcher.open_hotkey = None;
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    store.save(&settings).expect("saved");
    let loaded = store.load(UNIX_EPOCH).expect("loads");
    assert_eq!(loaded.warnings, []);
    assert_eq!(loaded.settings.quick_access, settings.quick_access);
    assert_eq!(loaded.settings.window_switcher, settings.window_switcher);
    let text = std::fs::read_to_string(store.path()).expect("read");
    assert!(text.contains("later = 1"));
}

#[test]
fn switcher_layout_round_trips_and_falls_back_to_list_on_missing_or_unknown() {
    use crate::settings::SwitcherLayout;

    // Missing layout and show_tabs keys default to `list` and `true`.
    let (_folder, settings, warnings) = load("[window_switcher]\nenabled = true\n");
    assert_eq!(settings.window_switcher.layout, SwitcherLayout::List);
    assert!(settings.window_switcher.show_tabs);
    assert_eq!(warnings, []);

    // `show_tabs = false` round-trips cleanly.
    {
        let folder = TempDir::new().expect("temp dir");
        let store = SettingsStore::new(folder.path().join("settings.toml"));
        let mut settings = Settings::default();
        settings.window_switcher.show_tabs = false;
        store.save(&settings).expect("saved");
        let loaded = store.load(UNIX_EPOCH).expect("loads");
        assert_eq!(loaded.warnings, []);
        assert!(!loaded.settings.window_switcher.show_tabs);
    }

    // Unknown value falls back to `list`, warns only for that key, and keeps the rest.
    let (_folder, settings, warnings) =
        load("[window_switcher]\nenabled = false\nlayout = \"carousel\"\nextra = 42\n");
    assert!(!settings.window_switcher.enabled);
    assert_eq!(settings.window_switcher.layout, SwitcherLayout::List);
    assert_eq!(warnings, [invalid("window_switcher.layout")]);

    // All four layouts round-trip cleanly.
    for layout in [
        SwitcherLayout::List,
        SwitcherLayout::Thumbnails,
        SwitcherLayout::Compact,
        SwitcherLayout::Columns,
    ] {
        let folder = TempDir::new().expect("temp dir");
        let store = SettingsStore::new(folder.path().join("settings.toml"));
        let mut settings = Settings::default();
        settings.window_switcher.layout = layout;
        store.save(&settings).expect("saved");
        let loaded = store.load(UNIX_EPOCH).expect("loads");
        assert_eq!(loaded.warnings, []);
        assert_eq!(loaded.settings.window_switcher.layout, layout);
    }
}
