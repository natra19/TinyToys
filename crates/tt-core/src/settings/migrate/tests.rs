use super::*;
use crate::settings::load;

fn read(text: &str) -> Settings {
    let document: Table = text.parse().expect("toml");
    load::from_document(document).expect("loads").0
}

fn shown(hotkey: Option<Hotkey>) -> String {
    hotkey.map_or_else(String::new, |hotkey| hotkey.to_string())
}

#[test]
fn every_old_default_moves_to_its_new_one() {
    let mut old = Settings::default();
    for (field, text) in MOVED {
        *field(&mut old) = Some(built_in(text));
    }
    let mut document = load::to_document(&old).expect("encodes");
    document.remove(MARKER);
    let (mut new, warnings) = load::from_document(document).expect("loads");
    assert!(warnings.is_empty());
    let mut defaults = Settings::default();
    for (field, old) in MOVED {
        let wanted = *field(&mut defaults);
        assert_ne!(wanted, Some(built_in(old)), "{old} did not change");
        assert_eq!(*field(&mut new), wanted, "from {old}");
    }
}

#[test]
fn a_chosen_and_a_cleared_shortcut_stay() {
    let settings = read(
        "[advanced_copy]\npopup_hotkey = \"Ctrl+Alt+K\"\nplain_text_hotkey = \"\"\n\
         [quick_access]\nopen_hotkey = \"Win+Alt+V\"\n",
    );
    assert_eq!(shown(settings.advanced_copy.popup_hotkey), "Ctrl+Alt+K");
    assert_eq!(settings.advanced_copy.plain_text_hotkey, None);
    // the old default of another action is a choice here
    assert_eq!(shown(settings.quick_access.open_hotkey), "Win+Alt+V");
}

#[test]
fn a_new_default_the_user_gave_away_leaves_the_old_one() {
    let settings =
        read("[advanced_copy]\npopup_hotkey = \"Win+Alt+V\"\njson_hotkey = \"Alt+Shift+V\"\n");
    assert_eq!(shown(settings.advanced_copy.popup_hotkey), "Win+Alt+V");
    assert_eq!(shown(settings.advanced_copy.json_hotkey), "Alt+Shift+V");
}

#[test]
fn it_happens_once() {
    let text = format!("{MARKER} = {CURRENT}\n[quick_access]\nopen_hotkey = \"Win+Alt+Q\"\n");
    assert_eq!(shown(read(&text).quick_access.open_hotkey), "Win+Alt+Q");
    let saved = load::to_document(&read("[quick_access]\n")).expect("encodes");
    assert_eq!(saved.get(MARKER), Some(&Value::Integer(CURRENT)));
}

#[test]
fn existing_files_without_windows_keys_asked_keep_their_value_unasked() {
    // Explicit true in an old file (including one that already has hotkey_defaults = 2).
    let with_true = read(&format!(
        "{MARKER} = {CURRENT}\n[screen_capture]\nuse_windows_keys = true\n"
    ));
    assert!(with_true.screen_capture.use_windows_keys);
    assert!(with_true.screen_capture.windows_keys_asked);

    // Explicit false in an old file stays false and counts as answered.
    let with_false = read(&format!(
        "{MARKER} = {CURRENT}\n[screen_capture]\nuse_windows_keys = false\n"
    ));
    assert!(!with_false.screen_capture.use_windows_keys);
    assert!(with_false.screen_capture.windows_keys_asked);

    // Missing use_windows_keys in an existing file relies on the old true default.
    for text in [
        format!("{MARKER} = {CURRENT}\n[general]\ntheme = \"dark\"\n"),
        "[screen_capture]\nauto_save = true\n".to_owned(),
    ] {
        let missing = read(&text);
        assert!(missing.screen_capture.use_windows_keys, "{text}");
        assert!(missing.screen_capture.windows_keys_asked, "{text}");
    }

    // Invalid use_windows_keys in an old file warns and falls back to the old true default.
    let document: Table = "[screen_capture]\nuse_windows_keys = \"yes\"\n"
        .parse()
        .expect("toml");
    let (invalid, warnings) = load::from_document(document).expect("loads");
    assert_eq!(warnings.len(), 1);
    assert!(invalid.screen_capture.use_windows_keys);
    assert!(invalid.screen_capture.windows_keys_asked);

    // Empty document stays unanswered and off.
    let empty = read("");
    assert!(!empty.screen_capture.use_windows_keys);
    assert!(!empty.screen_capture.windows_keys_asked);

    // Current-version file with windows_keys_asked = false stays unanswered and off.
    let current = read("[screen_capture]\nuse_windows_keys = false\nwindows_keys_asked = false\n");
    assert!(!current.screen_capture.use_windows_keys);
    assert!(!current.screen_capture.windows_keys_asked);
}
