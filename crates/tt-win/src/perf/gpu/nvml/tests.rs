use super::*;

#[test]
fn nvml_is_not_loaded_with_a_bad_or_unknown_driver() {
    assert!(blocked(Some("32.0.15.6624")));
    assert!(blocked(None));
    assert!(!blocked(Some("32.0.15.6636")));
    assert!(!blocked(Some("32.0.16.2147")));
}
