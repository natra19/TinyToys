use super::*;
use crate::assemble::{Input, assemble};
use crate::mask::Marked;
use crate::model::{Auth, Body, FORMAT, Request, RequestSettings, Row, SecretValue, TextBody};
use crate::vars::{Dynamic, Origin as Scope, Value, Variables};

const SECRET: &str = "topsecret 1";

fn wire(url: &str, edit: impl FnOnce(&mut Request)) -> Wire {
    let mut request = Request {
        format: FORMAT,
        name: "r".into(),
        method: "POST".into(),
        url: url.into(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::None,
        body: Body::Text(TextBody {
            text: "b".into(),
            content_type: None,
        }),
        settings: RequestSettings::default(),
        captures: Vec::new(),
    };
    edit(&mut request);
    let mut variables = Variables::default();
    variables.insert(Scope::Globals, "secret", Value::Secret(SECRET.into()));
    assemble(&Input {
        request: &request,
        collection: None,
        folders: &[],
        variables: &variables,
        dynamic: &Dynamic::new(0, [0; 20]),
        stored_secret: &|_| None,
        cookies: &jar,
        user_agent: "t",
        boundary: "b",
    })
    .expect("assembles")
}

fn jar(url: &Url) -> Option<String> {
    Some(format!("jar={}", url.origin().host))
}

fn go(wire: &Wire, status: u16, location: &str) -> Redirect {
    follow(wire, status, Some(location), 0, &jar)
        .expect("within the limit")
        .expect("followed")
}

fn names(wire: &Wire) -> Vec<&str> {
    wire.headers.iter().map(|h| h.name.expose()).collect()
}

#[test]
fn reference_resolution_of_rfc_3986() {
    let base = "http://a/b/c/d;p?q";
    // Sections 5.4.1 and 5.4.2, without the fragments, which are not sent.
    for (reference, target) in [
        ("g", "http://a/b/c/g"),
        ("./g", "http://a/b/c/g"),
        ("g/", "http://a/b/c/g/"),
        ("/g", "http://a/g"),
        ("//g", "http://g"),
        ("?y", "http://a/b/c/d;p?y"),
        ("g?y", "http://a/b/c/g?y"),
        ("#s", "http://a/b/c/d;p?q"),
        ("g;x?y#s", "http://a/b/c/g;x?y"),
        ("", "http://a/b/c/d;p?q"),
        (".", "http://a/b/c/"),
        ("..", "http://a/b/"),
        ("../g", "http://a/b/g"),
        ("../..", "http://a/"),
        ("../../g", "http://a/g"),
        ("../../../g", "http://a/g"),
        ("/./g", "http://a/g"),
        ("/../g", "http://a/g"),
        ("g.", "http://a/b/c/g."),
        ("..g", "http://a/b/c/..g"),
        ("./g/.", "http://a/b/c/g/"),
        ("g;x=1/../y", "http://a/b/c/y"),
        ("g?y/../x", "http://a/b/c/g?y/../x"),
    ] {
        assert_eq!(
            reference::join(base, reference).as_deref(),
            Some(target),
            "{reference}"
        );
    }
    assert_eq!(reference::join(base, "g:h"), None);
    assert_eq!(reference::join(base, "http:g"), None);
}

#[test]
fn unusable_locations_leave_the_response_as_it_is() {
    let wire = wire("a.test", |_| {});
    for location in [
        None,
        Some(""),
        Some("  "),
        Some("ftp://b/"),
        Some("mailto:a@b"),
        Some("https://user:pw@b/"),
        Some(r"https://a.test\@b/"),
        Some("https://"),
    ] {
        let followed = follow(&wire, 302, location, 0, &jar).expect("ok");
        assert!(followed.is_none(), "{location:?}");
    }
    for status in [200, 300, 304, 305] {
        assert!(
            follow(&wire, status, Some("/x"), 0, &jar)
                .expect("ok")
                .is_none()
        );
    }
}

#[test]
fn ten_redirects_are_followed_and_not_eleven() {
    let wire = wire("a.test", |_| {});
    assert!(
        follow(&wire, 302, Some("/x"), 9, &jar)
            .expect("ok")
            .is_some()
    );
    let error = follow(&wire, 302, Some("/x"), 10, &jar).expect_err("limit");
    assert_eq!(error.to_string(), "More than 10 redirects.");
}

#[test]
fn method_and_body_per_status() {
    for (method, status, sent, keeps_body) in [
        ("POST", 301, "GET", false),
        ("POST", 302, "GET", false),
        ("PUT", 301, "PUT", true),
        ("QUERY", 302, "QUERY", true),
        ("PUT", 303, "GET", false),
        ("GET", 303, "GET", false),
        ("HEAD", 303, "HEAD", true),
        ("POST", 307, "POST", true),
        ("POST", 308, "POST", true),
    ] {
        let first = wire("a.test", |r| {
            r.method = method.into();
            r.headers = vec![Row {
                name: "Content-Language".into(),
                value: "en".into(),
                enabled: true,
            }];
        });
        let next = go(&first, status, "/next").wire;
        let case = format!("{method} {status}");
        assert_eq!(next.method, sent, "{case}");
        assert_eq!(next.body != WireBody::None, keeps_body, "{case}");
        assert_eq!(next.has_header("Content-Type"), keeps_body, "{case}");
        assert_eq!(next.has_header("Content-Language"), keeps_body, "{case}");
    }
}

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.into(),
        value: value.into(),
        enabled: true,
    }
}

fn loaded() -> Wire {
    let mut wire = wire("https://a.test/x", |r| {
        r.headers = vec![
            row("Authorization", "Bearer abc"),
            row("Proxy-Authorization", "p"),
            row("Host", "a.test"),
            row("X-Api-Key", "k"),
            row("X-Amz-Security-Token", "t"),
            row("X-Plain", "1"),
            row("X-Mine", "{{secret}}"),
        ];
    });
    wire.api_key_header = Some(Marked::plain("X-Plain"));
    wire
}

#[test]
fn credentials_do_not_follow_to_another_origin() {
    for location in [
        "https://b.test/",
        "//a.test.evil.test/",
        "http://a.test/",
        "https://a.test:444/",
    ] {
        let redirect = go(&loaded(), 307, location);
        assert!(redirect.cross_origin, "{location}");
        assert!(redirect.secrets_dropped);
        assert_eq!(
            names(&redirect.wire),
            ["Cookie", "Content-Type", "User-Agent", "Accept-Encoding"],
            "{location}"
        );
        // `Host` goes too but is no credential.
        assert_eq!(redirect.dropped.len(), 6);
        // The jar is asked for the new host.
        assert_ne!(redirect.wire.headers[0].value.expose(), "");
        let back = go(&redirect.wire, 307, "https://a.test/");
        assert!(!back.wire.has_header("Authorization"));
    }
}

#[test]
fn credentials_stay_on_the_same_origin() {
    for location in ["/y", "https://A.TEST:443/y", "y?z"] {
        let redirect = go(&loaded(), 307, location);
        assert!(!redirect.cross_origin, "{location}");
        assert!(redirect.wire.has_header("Authorization"));
        assert!(redirect.wire.has_header("Host"));
        assert!(!redirect.secrets_dropped && redirect.dropped.is_empty());
    }
}

#[test]
fn an_upgrade_to_https_on_default_ports_is_the_same_origin() {
    let first = |url: &str| wire(url, |r| r.headers = vec![row("Authorization", "a")]);
    assert!(!go(&first("http://a.test"), 308, "https://a.test/").cross_origin);
    assert!(go(&first("http://a.test:8080"), 308, "https://a.test/").cross_origin);
    assert!(go(&first("http://a.test"), 308, "https://a.test:8443/").cross_origin);
}

#[test]
fn deferred_auth_and_signatures() {
    let digest = |r: &mut Request| {
        r.auth = Auth::Digest {
            user_name: "u".into(),
            password: SecretValue::Template("p".into()),
        };
    };
    let mut first = wire("https://a.test", digest);
    first
        .add_auth_header("Authorization", Marked::plain("Digest x"))
        .expect("added");
    let same = go(&first, 307, "/y").wire;
    assert!(same.deferred.is_some() && !same.has_header("Authorization"));
    let other = go(&first, 307, "https://b.test");
    assert!(other.wire.deferred.is_none() && other.secrets_dropped);

    let certificate = wire("https://a.test", |r| r.auth = Auth::ClientCert);
    assert!(
        go(&certificate, 302, "https://b.test")
            .wire
            .deferred
            .is_none()
    );
}

#[test]
fn a_secret_body_to_another_origin_asks_first() {
    let first = wire("https://a.test", |r| {
        r.body = Body::Text(TextBody {
            text: "k={{secret}}".into(),
            content_type: None,
        });
    });
    assert!(go(&first, 307, "https://b.test").asks_about_body);
    assert!(!go(&first, 307, "/same").asks_about_body);
    // Dropped with the method change.
    assert!(!go(&first, 302, "https://b.test").asks_about_body);
}

#[test]
fn a_secret_echoed_in_location_stays_masked() {
    let first = wire("https://a.test/?t={{secret}}", |_| {});
    let redirect = go(&first, 307, "https://b.test/cb?echo=topsecret%201&n=1");
    assert_eq!(
        redirect.wire.url.full().masked(),
        "https://b.test/cb?echo=••••••••&n=1"
    );
    assert!(!format!("{redirect:?}").contains("topsecret"));
    let relative = go(&first, 307, "?again=topsecret%201");
    assert!(!relative.wire.url.full().masked().contains("topsecret"));
}

#[test]
fn location_is_encoded_like_a_typed_url() {
    let first = wire("https://a.test", |_| {});
    let next = go(&first, 302, "/é x?y=%20#frag").wire;
    assert_eq!(next.url.full().expose(), "https://a.test/%C3%A9%20x?y=%20");
}
