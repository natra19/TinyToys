use super::*;

#[test]
fn a_code_is_written_as_a_normal_entry_without_markers() {
    let (items, retention, privacy) = arguments("#2F6FEB");
    assert!(matches!(&items[..], [Item::Text(text)] if text == "#2F6FEB"));
    assert_eq!(retention, Retention::Normal);
    assert_eq!(privacy, Privacy::default());
    assert!(!privacy.is_private() && !privacy.is_own_write());
}
