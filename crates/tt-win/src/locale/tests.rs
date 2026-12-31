use super::*;

fn parsed(decimal: Option<&str>, group: Option<&str>) -> (char, Option<char>) {
    let separators = from_text(decimal.map(str::to_owned), group.map(str::to_owned));
    (separators.decimal, separators.group)
}

#[test]
fn takes_the_locale_separators() {
    assert_eq!(parsed(Some(","), Some(".")), (',', Some('.')));
    assert_eq!(parsed(Some(","), Some("\u{a0}")), (',', Some('\u{a0}')));
}

#[test]
fn falls_back_for_what_cannot_be_used() {
    assert_eq!(parsed(None, None), ('.', Some(',')));
    assert_eq!(parsed(Some("::"), Some("")), ('.', None));
    assert_eq!(parsed(Some("5"), Some("ab")), ('.', None));
}

#[test]
fn never_gives_one_character_two_roles() {
    assert_eq!(parsed(Some(","), None), (',', None));
    assert_eq!(parsed(Some("."), Some(".")), ('.', None));
}

#[test]
fn reads_the_current_locale() {
    // Whatever the machine says, the two roles stay apart.
    let separators = separators();
    assert_ne!(Some(separators.decimal), separators.group);
}
