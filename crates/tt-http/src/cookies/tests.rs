use super::*;
use crate::assemble::Url;
use crate::mask::Marked;

const NOW: i64 = 1_800_000_000;
const KEY: JarKey = JarKey::Unsaved;

fn url(text: &str) -> Url {
    Url::parse(&Marked::plain(text)).unwrap()
}

fn set(jars: &mut Jars, from: &str, header: &str) -> bool {
    jars.store(&KEY, &url(from), header, NOW)
}

fn sent(jars: &Jars, to: &str) -> Option<String> {
    jars.header(&KEY, &url(to), NOW)
}

#[test]
fn host_only_domain_and_path_rules() {
    let mut jars = Jars::default();
    assert!(set(&mut jars, "https://api.example.com/v1/login", "a=1"));
    assert!(set(
        &mut jars,
        "https://api.example.com/",
        "b=2; Domain=.Example.com"
    ));
    assert_eq!(
        sent(&jars, "https://api.example.com/v1/x").as_deref(),
        Some("a=1; b=2")
    );
    assert_eq!(
        sent(&jars, "https://api.example.com/v1x").as_deref(),
        Some("b=2")
    );
    assert_eq!(
        sent(&jars, "https://www.example.com/").as_deref(),
        Some("b=2")
    );
    assert_eq!(sent(&jars, "https://example.com.evil.test/"), None);
    assert_eq!(sent(&jars, "https://badexample.com/"), None);
}

#[test]
fn domains_that_are_refused() {
    let mut jars = Jars::default();
    for (from, domain) in [
        ("https://example.com/", "other.com"),
        ("https://example.com/", "com"),
        ("https://example.com/", "a.example.com"),
        ("https://a.co.uk/", "co.uk"),
        ("https://shop.com.vn/", "com.vn"),
        ("https://127.0.0.1/", "0.0.1"),
        ("https://example.com/", "exämple.com"),
        ("https://a.example.com/", "example.com."),
    ] {
        let header = format!("a=1; Domain={domain}");
        assert!(!set(&mut jars, from, &header), "{from} {domain}");
    }
    // The host itself as Domain makes a host-only cookie.
    assert!(set(&mut jars, "http://localhost/", "a=1; Domain=localhost"));
    assert!(jars.cookies(&KEY, NOW)[0].host_only);
    assert!(set(
        &mut jars,
        "https://a.example.co.uk/",
        "b=1; Domain=example.co.uk"
    ));
}

#[test]
fn secure_prefixes_and_same_site() {
    let mut jars = Jars::default();
    assert!(!set(&mut jars, "http://example.com/", "a=1; Secure"));
    assert!(!set(
        &mut jars,
        "https://example.com/",
        "a=1; SameSite=None"
    ));
    for bad in [
        "__Secure-a=1",
        "__SECURE-a=1",
        "__Host-a=1; Secure",
        "__Host-a=1; Path=/",
        "__Host-a=1; Secure; Path=/; Domain=example.com",
        "__Host-nameless",
    ] {
        assert!(!set(&mut jars, "https://example.com/", bad), "{bad}");
    }
    assert!(set(
        &mut jars,
        "https://example.com/",
        "__Host-a=1; Secure; Path=/"
    ));
    assert_eq!(sent(&jars, "http://example.com/"), None);
    assert!(set(&mut jars, "http://127.0.0.1/", "s=1; Secure"));
    assert_eq!(sent(&jars, "http://127.0.0.1/").as_deref(), Some("s=1"));
    // An insecure response does not replace a secure cookie.
    assert!(set(
        &mut jars,
        "https://example.com/",
        "s=safe; Secure; Path=/"
    ));
    assert!(!set(&mut jars, "http://example.com/", "s=evil; Path=/"));
}

#[test]
fn expiry_replacement_and_dates() {
    let mut jars = Jars::default();
    let from = "https://example.com/";
    set(&mut jars, from, "a=1; Max-Age=10");
    set(&mut jars, from, "s=2");
    assert_eq!(
        jars.header(&KEY, &url(from), NOW + 10).as_deref(),
        Some("s=2")
    );
    assert!(set(&mut jars, from, "a=gone; Max-Age=0"));
    assert_eq!(sent(&jars, from).as_deref(), Some("s=2"));
    assert!(set(
        &mut jars,
        from,
        "s=x; Expires=Thu, 01 Jan 1970 00:00:00 GMT"
    ));
    assert_eq!(sent(&jars, from), None);
    let expires = |header: &str| parse(&url(from), header, NOW).unwrap().expires;
    assert_eq!(
        expires("a=1; expires=Wed, 09-Jun-99 10:18:14 GMT"),
        Some(928_923_494)
    );
    assert_eq!(expires("a=1; Expires=Fri, 29 Feb 2030 00:00:00 GMT"), None);
    assert_eq!(expires("a=1; Expires=nonsense"), None);
    assert_eq!(
        expires("a=1; Expires=1 Jan 9999 00:00:00"),
        Some(NOW + MAX_AGE)
    );
    assert_eq!(
        expires("a=1; Max-Age=999999999999999999999"),
        Some(NOW + MAX_AGE)
    );
    assert_eq!(expires("a=1; Max-Age=5x; Max-Age="), None);
    // Max-Age wins over Expires.
    assert_eq!(
        expires("a=1; Max-Age=5; Expires=1 Jan 2100 0:0:0"),
        Some(NOW + 5)
    );
}

#[test]
fn hostile_headers() {
    let mut jars = Jars::default();
    let from = "https://example.com/a/b";
    for bad in ["", "=", " ; Path=/", "a=1\r\nX: y", "a=\0"] {
        assert!(!set(&mut jars, from, bad), "{bad:?}");
    }
    let long = format!("a={}", "x".repeat(MAX_COOKIE));
    assert!(!set(&mut jars, from, &long));
    assert!(!set(&mut jars, from, &"a=1;".repeat(10_000)));
    // A long attribute is ignored, a nameless cookie goes out as its value.
    let attribute = format!("bare; Path=/{}", "p".repeat(2000));
    assert!(set(&mut jars, from, &attribute));
    assert_eq!(jars.cookies(&KEY, NOW)[0].path, "/a");
    assert_eq!(sent(&jars, from).as_deref(), Some("bare"));
    let header = "Bearer=ti\u{1ebf}ng; Path=relative; ;=; SameSite=weird";
    for at in (0..header.len()).filter(|at| header.is_char_boundary(*at)) {
        let _ = parse(&url(from), &header[..at], NOW);
    }
}

#[test]
fn limits_keep_the_newest() {
    let mut jars = Jars::default();
    for n in 0..MAX_PER_DOMAIN + 5 {
        let header = format!("c{n}=1");
        jars.store(&KEY, &url("https://example.com/"), &header, NOW + n as i64);
    }
    let cookies = jars.cookies(&KEY, NOW);
    assert_eq!(cookies.len(), MAX_PER_DOMAIN);
    assert!(cookies.iter().all(|c| c.name != "c0"));
    for host in 0..=MAX_PER_JAR / MAX_PER_DOMAIN {
        for n in 0..MAX_PER_DOMAIN {
            let from = url(&format!("https://h{host}.test/"));
            jars.store(&KEY, &from, &format!("c{n}=1"), NOW + 1000);
        }
    }
    assert_eq!(jars.cookies(&KEY, NOW).len(), MAX_PER_JAR);
}

#[test]
fn jars_are_apart_and_survive_the_round_trip() {
    let mut jars = Jars::default();
    let from = url("https://example.com/");
    let other = JarKey::Collection {
        key: crate::store::trust::CollectionKey::globals(),
        environment: "dev".to_owned(),
    };
    jars.store(&other, &from, "token=SECRETVALUE", NOW);
    assert_eq!(sent(&jars, "https://example.com/"), None);
    assert!(!format!("{jars:?} {:?}", jars.cookies(&other, NOW)).contains("SECRETVALUE"));
    let decoded = Jars::decode(&jars.encode().unwrap()).unwrap();
    assert_eq!(
        decoded.header(&other, &from, NOW).as_deref(),
        Some("token=SECRETVALUE")
    );
    assert!(Jars::decode(b"").is_some());
    assert!(Jars::decode(b"{\"version\":9,\"jars\":[]}").is_none());
    assert!(Jars::decode(b"\xff garbage").is_none());
    let mut moved = decoded;
    moved.renamed(&other, &KEY);
    assert_eq!(
        sent(&moved, "https://example.com/").as_deref(),
        Some("token=SECRETVALUE")
    );
    let cookie = moved.cookies(&KEY, NOW)[0].clone();
    moved.remove(&KEY, &cookie);
    assert!(moved.cookies(&KEY, NOW).is_empty());
}

#[test]
fn a_typed_cookie_is_edited_in_place_and_sent() {
    let mut jars = Jars::default();
    set(&mut jars, "https://api.example.com/", "a=1");
    let seen = jars.generation();
    let (at, mut cookie) = {
        let (at, cookie) = jars.entries(&KEY, NOW)[0];
        (at, cookie.clone())
    };
    cookie.value = "2".into();
    assert!(jars.edit(&KEY, at, cookie.clone()));
    assert_eq!(jars.generation(), seen, "positions still hold");
    assert_eq!(
        sent(&jars, "https://api.example.com/").as_deref(),
        Some("a=2")
    );
    assert!(jars.holds(&KEY, &cookie));
    cookie.name = "b".into();
    assert!(!jars.holds(&KEY, &cookie));
    assert!(jars.put(&KEY, cookie.clone(), NOW));
    assert_ne!(jars.generation(), seen);
    cookie.value = "x".repeat(MAX_COOKIE);
    assert!(!jars.edit(&KEY, at, cookie));
    jars.remove_at(&KEY, at);
    assert_eq!(
        sent(&jars, "https://api.example.com/").as_deref(),
        Some("b=2")
    );
}
