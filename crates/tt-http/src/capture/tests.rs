use super::*;

fn origin() -> Origin {
    Origin {
        https: true,
        host: "auth.test".to_owned(),
        port: 443,
    }
}

fn row(from: CaptureSource, path: &str) -> Capture {
    Capture {
        from,
        path: path.to_owned(),
        variable: "v".to_owned(),
        secret: false,
        keep: CaptureKeep::UntilClosed,
    }
}

fn one(row: Capture, body: Option<&str>) -> Result<Captured, CaptureError> {
    let origin = origin();
    let headers = [
        ("X-Id".to_owned(), "first".to_owned()),
        ("x-id".to_owned(), "second".to_owned()),
    ];
    let response = Response {
        origin: &origin,
        status: 201,
        headers: &headers,
        set_cookies: &["sid=old; Path=/", "sid=new; HttpOnly", "bad\r=1"]
            .map(|header| (origin.clone(), header.to_owned())),
        body,
        truncated: false,
    };
    capture(&[row], &response).remove(0)
}

fn json(path: &str, body: &str) -> Result<String, CaptureError> {
    one(row(CaptureSource::Json, path), Some(body)).map(|c| c.value)
}

const BODY: &str = "\u{feff} {\"items\": [ {\"id\": 9007199254740993, \"a b\": \"t\\u00e9\\n\"},\n\
    {\"n\": 1.50e+2, \"o\": {\"z\": [ 1 , \" , } \" ], \"a\": null}} ], \"d\": 1, \"d\": true}";

#[test]
fn paths_take_values_as_written() {
    assert_eq!(json("$.items[0].id", BODY).unwrap(), "9007199254740993");
    assert_eq!(json("$.items[0][\"a b\"]", BODY).unwrap(), "té\n");
    assert_eq!(json("$[\"items\"][1].n", BODY).unwrap(), "1.50e+2");
    assert_eq!(
        json("$.items[1].o", BODY).unwrap(),
        "{\"z\":[1,\" , } \"],\"a\":null}"
    );
    assert_eq!(json("$.items[1].o.a", BODY).unwrap(), "null");
    assert_eq!(json("$.d", BODY).unwrap(), "true");
    assert_eq!(json("$", " 5 ").unwrap(), "5");
}

#[test]
fn bad_paths_and_missing_values() {
    for bad in [
        "", "items", "$.", "$..a", "$[", "$[]", "$[-1]", "$['a']", "$[\"a]", "$x", "$[1", "$.a b",
    ] {
        assert!(
            matches!(json(bad, "{}"), Err(CaptureError::Path(_))),
            "{bad}"
        );
    }
    let deep = format!("${}", ".a".repeat(65));
    assert!(matches!(json(&deep, "{}"), Err(CaptureError::Path(_))));
    for path in ["$.nope", "$.items[2]", "$.items.id", "$.d.x", "$[0]"] {
        assert_eq!(
            json(path, BODY),
            Err(CaptureError::Missing(path.to_owned()))
        );
    }
    assert_eq!(json("$.a", "{\"a\":1"), Err(CaptureError::NotJson));
    assert_eq!(json("$.a", "<html>"), Err(CaptureError::NotJson));
    assert!(matches!(
        one(row(CaptureSource::Json, "$"), None),
        Err(CaptureError::Missing(_))
    ));
}

#[test]
fn every_cut_of_a_body_and_deep_nesting_are_safe() {
    for at in 0..BODY.len() {
        if BODY.is_char_boundary(at) {
            let _ = json("$.items[1].o.z[1]", &BODY[..at]);
            let _ = path_at(&BODY[..at], at / 2);
        }
        let _ = path_at(BODY, at);
    }
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(
        json("$[0][0][1]", &deep),
        Err(CaptureError::Missing("$[0][0][1]".to_owned()))
    );
    assert_eq!(path_at(&deep, 100_000), None);
}

#[test]
fn large_values_are_refused() {
    let big = "x".repeat(MAX_VALUE + 1);
    for body in [
        format!("{{\"a\":\"{big}\"}}"),
        format!("{{\"a\":[\"{big}\"]}}"),
    ] {
        assert_eq!(
            json("$.a", &body),
            Err(CaptureError::TooLarge("$.a".to_owned()))
        );
    }
}

#[test]
fn status_header_cookie_and_names() {
    let taken = |from, path| one(row(from, path), None).unwrap();
    assert_eq!(taken(CaptureSource::Status, "").value, "201");
    assert_eq!(taken(CaptureSource::Header, "X-ID").value, "first");
    let cookie = taken(CaptureSource::Cookie, "sid");
    assert_eq!(cookie.value, "new");
    assert!(cookie.secret && !format!("{cookie:?}").contains("new"));
    assert!(one(row(CaptureSource::Cookie, "no"), None).is_err());
    for name in ["", "a b", "$uuid", " v", "a}}{{b", "x{"] {
        let mut bad = row(CaptureSource::Status, "");
        bad.variable = name.to_owned();
        assert_eq!(one(bad, None), Err(CaptureError::Name), "{name:?}");
    }
}

#[test]
fn a_captured_value_is_never_expanded_and_knows_its_server() {
    let captured = one(row(CaptureSource::Json, "$"), Some("\"{{token}}\"")).unwrap();
    assert_eq!(captured.to_value(), Value::Tracked("{{token}}".to_owned()));
    assert_eq!(captured.origin, origin());
    let origin = origin();
    let cut = Response {
        origin: &origin,
        status: 200,
        headers: &[],
        set_cookies: &[],
        body: None,
        truncated: true,
    };
    assert!(capture(&[row(CaptureSource::Status, "")], &cut).is_empty());
}

#[test]
fn the_path_of_a_selection() {
    let at = |needle: &str| path_at(BODY, BODY.find(needle).unwrap()).unwrap();
    assert_eq!(at("900719"), "$.items[0].id");
    assert_eq!(at("\"a b\""), "$.items[0][\"a b\"]");
    assert_eq!(at(" , } "), "$.items[1].o.z[1]");
    assert_eq!(at("{\"items"), "$");
    assert_eq!(path_at(BODY, 0), None);
    assert_eq!(path_at("nope", 0), None);
}

#[test]
fn a_cookie_carries_the_origin_of_the_hop_that_set_it() {
    let last = origin();
    let mut first = origin();
    first.host = "first.test".to_owned();
    let cookies = [
        (first.clone(), "sid=1".to_owned()),
        (last.clone(), "other=2".to_owned()),
    ];
    let response = Response {
        origin: &last,
        status: 200,
        headers: &[],
        set_cookies: &cookies,
        body: None,
        truncated: false,
    };
    let rows = [
        row(CaptureSource::Cookie, "sid"),
        row(CaptureSource::Cookie, "other"),
    ];
    let found: Vec<Origin> = capture(&rows, &response)
        .into_iter()
        .map(|captured| captured.expect("a cookie").origin)
        .collect();
    assert_eq!(found, [first, last]);
}
