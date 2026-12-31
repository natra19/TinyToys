use super::*;

fn append(collection: &mut Collection, before: u32, selection: &str, after: u32) -> String {
    let items = collection
        .prepare(before, selection, "\r\n")
        .expect("within the limit");
    let text = items.text().to_owned();
    collection.commit(items, after);
    text
}

#[test]
fn two_appends_join_with_the_separator_and_count_two() {
    let mut collection = Collection::new();
    assert_eq!(append(&mut collection, 1, "one", 3), "one");
    assert_eq!(append(&mut collection, 3, "two", 5), "one\r\ntwo");
    assert_eq!(collection.count(5), 2);
}

#[test]
fn another_clipboard_change_starts_a_new_collection() {
    let mut collection = Collection::new();
    append(&mut collection, 1, "one", 3);
    assert_eq!(collection.count(4), 0);
    assert_eq!(append(&mut collection, 4, "two", 6), "two");
    assert_eq!(collection.count(6), 1);
}

#[test]
fn clear_starts_over_at_one() {
    let mut collection = Collection::new();
    append(&mut collection, 1, "one", 3);
    collection.clear();
    assert_eq!(collection.count(3), 0);
    assert_eq!(append(&mut collection, 3, "two", 5), "two");
}

#[test]
fn a_restore_keeps_a_live_collection_only() {
    let mut collection = Collection::new();
    append(&mut collection, 1, "one", 3);
    collection.restored(3, 8);
    assert_eq!(collection.count(8), 1);
    collection.restored(9, 11);
    assert_eq!(collection.count(11), 0);
    assert_eq!(collection.count(8), 1);
}

#[test]
fn going_over_the_limit_keeps_the_previous_state() {
    let mut collection = Collection::new();
    append(&mut collection, 1, "one", 3);
    let big = "x".repeat(MAX_TEXT_BYTES - 3);
    let result = collection.prepare(3, &big, "\r\n");
    assert_eq!(result.map(|a| a.count()), Err(CollectionError::TooLarge));
    assert_eq!(collection.count(3), 1);
}

#[test]
fn debug_output_does_not_contain_the_text() {
    let mut collection = Collection::new();
    append(&mut collection, 1, "secret-marker", 3);
    let items = collection.prepare(3, "secret-other", " ").expect("fits");
    let printed = format!("{collection:?} {items:?}");
    assert!(!printed.contains("secret"), "{printed}");
}
