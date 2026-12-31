use super::*;

#[test]
fn only_a_repeating_hotkey_drops_no_repeat() {
    let mods = Modifiers {
        ctrl: false,
        alt: true,
        shift: true,
        win: false,
    };
    assert_eq!(flags(mods, false), MOD_NOREPEAT | MOD_ALT | MOD_SHIFT);
    assert_eq!(flags(mods, true), MOD_ALT | MOD_SHIFT);
}

#[test]
fn the_key_left_of_one_has_a_virtual_key() {
    // every Latin layout has it
    assert!(backquote_key().is_some());
}
