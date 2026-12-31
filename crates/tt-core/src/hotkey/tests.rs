use serde::{Deserialize, Serialize};

use super::*;

#[test]
fn spec_hotkeys_parse_and_format_canonically() {
    for (input, canonical) in [
        ("Win+Shift+V", "Win+Shift+V"),
        ("Ctrl+Win+Alt+C", "Ctrl+Win+Alt+C"),
        ("Win+Ctrl+T", "Ctrl+Win+T"),
        ("shift+WIN+v", "Win+Shift+V"),
        ("alt + ctrl + pagedown", "Ctrl+Alt+PageDown"),
        ("ctrl+f24", "Ctrl+F24"),
        ("Ctrl+\\", "Ctrl+\\"),
    ] {
        let hotkey: Hotkey = input.parse().expect("valid hotkey");
        assert_eq!(hotkey.to_string(), canonical);
        assert_eq!(hotkey.to_string().parse(), Ok(hotkey));
    }
}

#[test]
fn invalid_hotkeys_are_refused_with_the_reason() {
    for (input, error) in [
        ("V", HotkeyError::NoModifier),
        ("F5", HotkeyError::NoModifier),
        ("Ctrl+Alt", HotkeyError::NoKey),
        ("Ctrl+A+B", HotkeyError::TooManyKeys),
        ("Ctrl+Ctrl+A", HotkeyError::RepeatedModifier),
        ("Ctrl+F25", HotkeyError::UnknownKey),
        ("Ctrl++", HotkeyError::UnknownKey),
        ("", HotkeyError::UnknownKey),
        ("Shift+A", HotkeyError::ShiftOnly),
        ("Shift+7", HotkeyError::ShiftOnly),
    ] {
        assert_eq!(input.parse::<Hotkey>(), Err(error), "{input}");
    }
}

#[test]
fn shift_alone_is_allowed_with_other_keys() {
    assert!("Shift+F2".parse::<Hotkey>().is_ok());
    for text in [
        "Shift+Insert",
        "Shift+Delete",
        "Shift+Space",
        "Shift+Tab",
        "Shift+;",
    ] {
        assert_eq!(
            text.parse::<Hotkey>(),
            Err(HotkeyError::ShiftOnly),
            "{text}"
        );
    }
    assert_eq!("Alt+F4".parse::<Hotkey>(), Err(HotkeyError::Reserved));
    assert!("Ctrl+Alt+F4".parse::<Hotkey>().is_ok());
}

#[test]
fn virtual_key_codes_match_windows() {
    for (name, code) in [
        ("A", 0x41),
        ("Z", 0x5A),
        ("0", 0x30),
        ("9", 0x39),
        ("F1", 0x70),
        ("F24", 0x87),
        ("Left", 0x25),
        ("Delete", 0x2E),
        ("Enter", 0x0D),
        ("`", 0xC0),
    ] {
        assert_eq!(Key::from_name(name).map(Key::virtual_key), Some(code));
    }
}

#[test]
fn labels_list_each_key_cap() {
    let hotkey: Hotkey = "ctrl+win+alt+shift+space".parse().expect("valid");
    assert_eq!(hotkey.labels(), ["Ctrl", "Win", "Alt", "Shift", "Space"]);
    assert!(hotkey.modifiers().contains(Modifiers::WIN | Modifiers::ALT));
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Holder {
    #[serde(with = "optional")]
    hotkey: Option<Hotkey>,
}

#[test]
fn serde_uses_a_string_and_empty_means_unassigned() {
    for text in ["hotkey = \"\"\n", "hotkey = \"Win+Shift+V\"\n"] {
        let holder: Holder = toml::from_str(text).expect("valid");
        assert_eq!(holder.hotkey.is_none(), text.contains("\"\""));
        assert_eq!(toml::to_string(&holder).expect("serializes"), text);
    }
    assert!(toml::from_str::<Holder>("hotkey = \"Shift+A\"").is_err());
}
