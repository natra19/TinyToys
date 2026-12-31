use super::*;

const NOW: i64 = 1_800_000_000;
const HOST: &str = "api.example.com";

fn names(pasted: &Pasted) -> Vec<(&str, &str)> {
    let cookies = pasted.cookies.iter();
    cookies
        .map(|c| (c.name.as_str(), c.value.as_str()))
        .collect()
}

#[test]
fn a_cookie_header_with_and_without_its_name() {
    for text in [
        "Cookie: sid=abc; theme=\"dark blue\"; q=a=b==; empty=",
        "sid=abc; theme=\"dark blue\"; q=a=b==; empty=",
    ] {
        let got = read(text, HOST, NOW);
        assert_eq!(
            names(&got),
            [
                ("sid", "abc"),
                ("theme", "\"dark blue\""),
                ("q", "a=b=="),
                ("empty", "")
            ],
            "{text}"
        );
        assert!(got.problems.is_empty(), "{:?}", got.problems);
        let sid = &got.cookies[0];
        assert!(sid.host_only && sid.domain == HOST && sid.path == "/");
        assert!(sid.expires.is_none() && !sid.secure);
    }
}

#[test]
fn prefixed_names_get_what_their_prefix_promises() {
    let got = read("__Host-a=1; __Secure-b=2", HOST, NOW);
    assert!(got.cookies.iter().all(|c| c.secure && c.path == "/"));
    let table = "__Host-a\t1\t.example.com\t/\tSession\t4\t\t✓";
    let got = read(table, HOST, NOW);
    assert!(got.cookies.is_empty());
    assert_eq!(
        got.problems,
        ["__Host-a: a __Host- cookie has path / and no Domain."]
    );
}

#[test]
fn set_cookie_lines_keep_their_attributes() {
    let text = "Set-Cookie: a=1; Path=/v1; Secure; HttpOnly; Max-Age=60\n\
                b=2; Domain=example.com\n\
                Set-Cookie: c=3; Domain=other.test";
    let got = read(text, HOST, NOW);
    assert_eq!(names(&got), [("a", "1"), ("b", "2")]);
    let a = &got.cookies[0];
    assert!(a.secure && a.http_only && a.path == "/v1" && a.expires == Some(NOW + 60));
    assert!(!got.cookies[1].host_only && got.cookies[1].domain == "example.com");
    assert_eq!(got.problems, ["Line 3: this Set-Cookie would be refused."]);
}

#[test]
fn rows_of_the_developer_tools_table() {
    let text = "Name\tValue\tDomain\tPath\tExpires / Max-Age\tSize\tHttpOnly\tSecure\tSameSite\n\
                sid\tabc\t.example.com\t/\t2027-03-01T10:00:00.000Z\t6\t✓\t✓\tLax\t\t\tMedium\n\
                t\t\tapi.example.com\t/v1\tSession\t1\n\
                broken";
    let got = read(text, "", NOW);
    assert_eq!(names(&got), [("sid", "abc"), ("t", "")]);
    let sid = &got.cookies[0];
    assert!(!sid.host_only && sid.secure && sid.http_only);
    assert_eq!(sid.same_site, SameSite::Lax);
    assert_eq!(sid.expires, Some(1_803_895_200));
    assert!(got.cookies[1].host_only && got.cookies[1].expires.is_none());
    assert_eq!(got.problems, ["Line 4: not a row of the table."]);
}

#[test]
fn the_json_of_an_exporter() {
    let text = r#"[{"domain":".example.com","expirationDate":1803895200.5,"hostOnly":false,
        "httpOnly":true,"name":"sid","path":"/","secure":true,"session":false,"value":"abc"},
        {"name":"old","value":"x","expirationDate":5},
        {"name":"s","value":"y","expires":-1},
        {"value":"nameless"}]"#;
    let got = read(text, HOST, NOW);
    assert_eq!(names(&got), [("sid", "abc"), ("s", "y")]);
    assert_eq!(got.cookies[0].expires, Some(1_803_895_200));
    assert_eq!(got.cookies[1].domain, HOST);
    assert_eq!(
        got.problems,
        ["old: already expired.", "Entry 4: no name or value."]
    );
    let wrapped = r#"{"cookies":[{"name":"a","value":"1"}]}"#;
    assert_eq!(names(&read(wrapped, HOST, NOW)), [("a", "1")]);
    assert_eq!(read("[{", HOST, NOW).problems, ["This JSON can't be read."]);
}

#[test]
fn what_can_not_be_taken_is_said_without_its_value() {
    let long = "v".repeat(MAX_COOKIE);
    let got = read(&format!("big={long}; loose; =x; ok=1"), HOST, NOW);
    assert_eq!(names(&got), [("ok", "1")]);
    assert_eq!(got.problems.len(), 3, "{:?}", got.problems);
    assert!(got.problems.iter().all(|p| !p.contains(&long)));
    assert_eq!(read("a=1", "  ", NOW).problems, [NO_HOST]);
    assert!(read("  ", HOST, NOW).cookies.is_empty());
}

#[test]
fn a_later_cookie_of_the_same_place_wins() {
    let got = read("a=1; a=2", HOST, NOW);
    assert_eq!(names(&got), [("a", "2")]);
}

#[test]
fn only_more_than_a_value_opens_the_preview() {
    for yes in ["Cookie: a=1", "a=1; b=2", "a\tb", "[{\"name\":1}]"] {
        assert!(looks_like_cookies(yes), "{yes}");
    }
    for no in ["abc", "a=1", "eyJhbGciOiJ9.x==", "hello; world"] {
        assert!(!looks_like_cookies(no), "{no}");
    }
}
