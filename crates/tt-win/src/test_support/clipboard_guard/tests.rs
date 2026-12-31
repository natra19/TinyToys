use super::*;

#[test]
fn leaves_the_clipboard_when_a_person_may_have_copied() {
    assert!(may_restore(false, 9, 5), "nobody there: always restore");
    assert!(may_restore(true, 5, 5), "still the test's own write");
    assert!(!may_restore(true, 9, 5));
}
