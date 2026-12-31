//! The verdict in the block and what the footer holds.

use crate::module::tests::Setup;

fn verdict(setup: &Setup) -> (String, String) {
    setup.data(|d| (d.get_title().to_string(), d.get_detail().to_string()))
}

fn is(title: &str, detail: &str) -> (String, String) {
    (title.to_owned(), detail.to_owned())
}

#[test]
fn the_verdict_names_the_format_and_what_is_under_it() {
    let setup = Setup::opened();
    assert_eq!(verdict(&setup), is("No input", ""));
    setup.enter("{\n\"a\": 1\n}");
    assert_eq!(verdict(&setup), is("Valid JSON", "3 lines"));
    setup.enter("[1,]");
    let (title, detail) = verdict(&setup);
    assert_eq!(title, "Invalid JSON");
    assert!(detail.starts_with("Line 1, column "), "{detail}");
    assert_eq!(detail, setup.status());
    setup.enter("just words");
    assert_eq!(verdict(&setup), is("Choose a format.", ""));
    setup.enter("select 1");
    assert_eq!(verdict(&setup), is("SQL", "SQL is not checked. · 2 lines"));
    setup.enter("<!DOCTYPE a><a/>");
    let (title, detail) = verdict(&setup);
    assert_eq!(title, "XML");
    assert!(detail.starts_with("DOCTYPE isn't supported"), "{detail}");
}

#[test]
fn the_first_duplicate_key_is_in_the_footer_in_full() {
    let setup = Setup::opened();
    setup.enter("{\"a\":1,\"a\":2,\"a\":3}");
    let first = "Duplicate key \"a\" at line 1, column 8 (first at line 1)";
    assert_eq!(setup.data(|d| d.get_duplicate_first()), first);
    let line = setup.element("cf-duplicates");
    assert_eq!(line.accessible_label().as_deref(), Some("2 duplicate keys"));
    assert_eq!(line.accessible_description().as_deref(), Some(first));
    setup.enter("[1]");
    assert_eq!(setup.data(|d| d.get_duplicate_first()), "");
    assert!(setup.find("cf-duplicates").is_none());
}
