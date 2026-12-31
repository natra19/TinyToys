use super::edit::{apply, blank, read_expires};
use super::expires;

#[test]
fn expiry_is_read_in_full_and_shown_as_it_is_read() {
    assert_eq!(read_expires(" session "), Some(None));
    assert_eq!(read_expires(""), Some(None));
    assert_eq!(read_expires("2027-03"), None);
    let at = read_expires("2027-03-31 12:30").flatten().expect("a date");
    let mut cookie = blank("example.com");
    cookie.expires = Some(at);
    assert_eq!(expires(&cookie), "2027-03-31 12:30");
}

#[test]
fn typed_cells_never_split_the_header() {
    let mut cookie = blank("example.com");
    assert!(apply(&mut cookie, "name", "a=b;\r\n"));
    assert!(apply(&mut cookie, "value", "x=1; y"));
    assert_eq!(
        (cookie.name.as_str(), cookie.value.as_str()),
        ("ab", "x=1 y")
    );
    assert!(apply(&mut cookie, "domain", ".Example.ORG"));
    assert!(!cookie.host_only && cookie.domain == "example.org");
    assert!(!apply(&mut cookie, "path", "v1"));
}
