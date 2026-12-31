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
