use super::*;

fn with(exclude: bool, history: Option<u8>, own_write: Option<bool>) -> Privacy {
    Privacy {
        exclude: exclude.then(|| vec![0; 4]),
        history: history.map(|v| vec![v, 0, 0, 0]),
        cloud: None,
        own_write,
    }
}

fn names(privacy: &Privacy, marked: bool) -> Vec<&'static str> {
    privacy
        .formats_to_write(marked)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn detects_private_content_as_the_spec_says() {
    assert!(!with(false, None, None).is_private());
    assert!(!with(false, Some(1), None).is_private());
    assert!(with(false, Some(0), None).is_private());
    assert!(with(true, None, None).is_private());
}

#[test]
fn own_write_marker_keeps_public_content_public() {
    assert!(!with(true, None, Some(false)).is_private());
    assert!(with(true, None, Some(true)).is_private());
}

#[test]
fn writes_keep_private_flags_and_add_only_the_two_markers() {
    assert_eq!(names(&with(false, None, None), true), [EXCLUDE, OWN_WRITE]);
    assert!(names(&with(false, None, None), false).is_empty());
    assert_eq!(names(&with(true, Some(0), None), false), [EXCLUDE, HISTORY]);
    // A restored public snapshot written normally is public again.
    assert!(names(&with(true, None, Some(false)), false).is_empty());
    let private = with(false, Some(0), None).formats_to_write(true);
    assert_eq!(private.last().map(|f| f.1.clone()), Some(vec![1, 0, 0, 0]));
}

#[test]
fn an_unreadable_own_write_marker_counts_as_private() {
    assert!(original_was_private(None));
    assert!(original_was_private(Some(&[])));
    assert!(!original_was_private(Some(&[0, 0, 0, 0])));
}
