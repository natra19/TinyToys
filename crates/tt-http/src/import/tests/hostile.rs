use std::fmt::Write as _;

use super::*;
use crate::import::har;

const HAR: &str = r#"{"log": {"version": "1.2", "entries": [
 {"request": {"method": "POST", "url": "https://example.com/a?token=s3cr3t-marker-t#f",
   "headers": [{"name": ":authority", "value": "example.com"}, {"name": "Host", "value": "example.com"},
     {"name": "Authorization", "value": "Bearer s3cr3t-marker-a"},
     {"name": "Cookie", "value": "sid=s3cr3t-marker-c"},
     {"name": "content-type", "value": "application/json"}],
   "postData": {"mimeType": "application/json", "text": "{}"}}, "response": {}},
 {"request": {"method": "POST", "url": "https://example.com/f",
   "headers": [{"name": "Content-Type", "value": "application/x-www-form-urlencoded"}],
   "cookies": [{"name": "a", "value": "s3cr3t-marker-k"}],
   "postData": {"mimeType": "application/x-www-form-urlencoded", "params": [{"name": "a", "value": "1"}]}}}
]}}"#;

#[test]
fn har_entries_become_requests_without_secrets() {
    let bundle = har::import(HAR.as_bytes(), "trace", SEED).expect("imports");
    let first = request(&bundle, "POST /a");
    assert_eq!(first.url, "https://example.com/a?token={{token}}");
    assert!(matches!(first.auth, Auth::Bearer { .. }));
    assert_eq!(first.headers.len(), 2);
    assert_eq!(first.headers[0].value, "{{cookie}}");
    assert!(matches!(&first.body, Body::Json(b) if b.content_type.is_none()));
    let second = request(&bundle, "POST /f");
    assert!(matches!(&second.body, Body::Form(f) if f.len() == 1));
    assert_eq!(second.headers[0].name, "Cookie");
    assert!(reported(&bundle, "responses, cookies and timings"));
    assert!(!written(&bundle).contains(MARKER));
}

#[test]
fn har_stops_at_a_thousand_entries() {
    let entry = r#"{"request": {"method": "GET", "url": "https://example.com/"}}"#;
    let text = format!(
        r#"{{"log": {{"entries": [{}]}}}}"#,
        vec![entry; 1_001].join(",")
    );
    let bundle = har::import(text.as_bytes(), "x", SEED).expect("imports");
    assert_eq!(bundle.items.len(), 1_000);
    assert!(reported(&bundle, "1,000 entries"));
}

/// Every importer of one file.
fn all(bytes: &[u8]) -> [Result<Bundle, ImportError>; 5] {
    [
        postman::import(bytes, SEED),
        http_file::import(bytes, "x", SEED),
        http_file::environments(bytes, true, SEED),
        openapi::import(bytes, SEED),
        har::import(bytes, "x", SEED),
    ]
}

#[test]
fn cut_input_never_panics() {
    let fixtures = [
        super::postman_files::COLLECTION,
        super::http_file_files::FILE,
        super::openapi_files::YAML,
        HAR,
    ];
    for fixture in fixtures {
        let bytes = fixture.as_bytes();
        for end in (0..bytes.len()).step_by(7) {
            let _ = all(&bytes[..end]);
        }
    }
    for (path, text) in super::bruno_files::BRU
        .iter()
        .chain(&super::bruno_files::YML)
    {
        for end in (0..text.len()).step_by(3) {
            let files = [
                crate::import::bruno::SourceFile {
                    path: "bruno.json",
                    bytes: b"{}",
                },
                crate::import::bruno::SourceFile {
                    path: "opencollection.yml",
                    bytes: b"",
                },
                crate::import::bruno::SourceFile {
                    path,
                    bytes: &text.as_bytes()[..end],
                },
            ];
            let _ = crate::import::bruno::import(&files, "x", SEED);
            let _ = crate::import::bruno::import(&files[..1], "x", SEED);
        }
    }
}

#[test]
fn junk_and_oversized_input_is_refused() {
    let big = vec![b' '; MAX_INPUT + 1];
    for result in all(&big) {
        assert_eq!(result.map(|_| ()), Err(ImportError::TooLarge));
    }
    for junk in [
        &[0xff, 0xfe, 0x00][..],
        b"\x89PNG\r\n\x1a\n\0\0",
        b"\xc3\x28",
    ] {
        for result in all(junk) {
            assert!(result.is_err());
        }
    }
}

#[test]
fn deep_nesting_is_refused() {
    let json = format!(
        "{{\"log\": {}1{}}}",
        "[".repeat(100_000),
        "]".repeat(100_000)
    );
    assert_eq!(
        har::import(json.as_bytes(), "x", SEED).map(|_| ()),
        Err(ImportError::Invalid("JSON"))
    );
    let block: String = (0..500).fold(String::new(), |mut out, n| {
        let _ = writeln!(out, "{}a:", " ".repeat(n));
        out
    });
    let flow = format!("a: {}{}", "[".repeat(100_000), "]".repeat(100_000));
    for text in [block, flow] {
        assert_eq!(
            openapi::import(text.as_bytes(), SEED).map(|_| ()),
            Err(ImportError::Invalid("YAML"))
        );
    }
}

#[test]
fn yaml_aliases_can_not_multiply_size_or_depth() {
    let mut bomb = String::from("openapi: 3.0.0\na0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for n in 1..12 {
        let previous = vec![format!("*a{}", n - 1); 10].join(", ");
        let _ = writeln!(bomb, "a{n}: &a{n} [{previous}]");
    }
    let mut deep = format!(
        "openapi: 3.0.0\nb0: &b0 {}{}\n",
        "[".repeat(60),
        "]".repeat(60)
    );
    for n in 1..50 {
        let _ = writeln!(
            deep,
            "b{n}: &b{n} {}*b{}{}",
            "[".repeat(60),
            n - 1,
            "]".repeat(60)
        );
    }
    for text in [bomb, deep] {
        assert_eq!(
            openapi::import(text.as_bytes(), SEED).map(|_| ()),
            Err(ImportError::Invalid("YAML"))
        );
    }
}

#[test]
fn byte_order_marks_and_utf16_are_read() {
    let text = "### Ünï\nGET https://example.com\n";
    let mut utf8 = vec![0xef, 0xbb, 0xbf];
    utf8.extend(text.bytes());
    let mut le = vec![0xff, 0xfe];
    le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    let mut be = vec![0xfe, 0xff];
    be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    for bytes in [utf8, le, be] {
        let bundle = http_file::import(&bytes, "x", SEED).expect("imports");
        assert_eq!(bundle.requests()[0].1.name, "Ünï");
    }
}

#[test]
fn folders_and_requests_stop_at_the_store_limits() {
    let mut item = r#"{"name": "leaf", "request": "https://example.com"}"#.to_owned();
    for n in 0..30 {
        item = format!(r#"{{"name": "f{n}", "item": [{item}]}}"#);
    }
    let many = vec![r#"{"name": "r", "request": "https://example.com"}"#; 5_001].join(",");
    let text = format!(r#"{{"info": {{"name": "n"}}, "item": [{item}, {many}]}}"#);
    let bundle = postman::import(text.as_bytes(), SEED).expect("imports");
    let requests = bundle.requests();
    assert_eq!(requests.len(), 5_000);
    assert_eq!(requests[0].0.len(), 10);
    assert!(reported(&bundle, "10 deep"));
    assert!(reported(&bundle, "5,000 requests"));
}

#[test]
fn hostile_names_and_the_report_stay_bounded() {
    let text = r#"{"info": {"name": "..\\..\\evil\u0000"}, "item": [
        {"name": "https://ann:s3cr3t-marker@example.com/a?key=s3cr3t-marker", "request": {"url": "https://example.com",
         "auth": {"type": "s3cr3t/marker\n<script>"}}}]}"#;
    let bundle = postman::import(text.as_bytes(), SEED).expect("imports");
    assert!(!bundle.collection.name.contains('\0'));
    let report = bundle.report.to_text();
    assert!(!report.contains(MARKER), "{report}");
    assert!(!report.contains('<'));
}

#[test]
fn repeated_content_stays_linear_and_bounded() {
    // Many different credentials under one name, and many variables.
    let mut text = String::new();
    for n in 0..5_000 {
        let _ = write!(
            text,
            "###\n@v{n} = 1\nGET https://example.com\nCookie: {n}\n"
        );
    }
    let bundle = http_file::import(text.as_bytes(), "x", SEED).expect("imports");
    assert_eq!(bundle.secrets.len(), 5_000);
    assert_eq!(bundle.collection.variables.len(), 7_000);

    let big = "x".repeat(1024 * 1024);
    let mut text = format!(
        "openapi: 3.0.0\nx: {{get: {{description: ok, requestBody: {{content: {{multipart/form-data: {{example: {{a: {big}}}}}}}}}}}}}\npaths:\n"
    );
    for n in 0..1_000 {
        let _ = writeln!(text, "  /p{n}: {{$ref: \"#/x\"}}");
    }
    let bundle = openapi::import(text.as_bytes(), SEED).expect("imports");
    assert!(bundle.requests().len() < 40);
    assert!(reported(&bundle, "more content"));
}

#[test]
fn folders_past_the_most_give_their_content_to_the_level_above() {
    let mut items = vec![r#"{"name": "f", "item": []}"#.to_owned(); 5_000];
    items.push(
        r#"{"name": "last", "item": [{"name": "kept", "request": {"url": "https://a.test"}}]}"#
            .to_owned(),
    );
    let file = format!(
        r#"{{"info": {{"name": "n", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"}},
        "item": [{}]}}"#,
        items.join(",")
    );
    let bundle = crate::import::postman::import(file.as_bytes(), SEED).expect("imports");
    let folders = bundle
        .items
        .iter()
        .filter(|item| matches!(item, Item::Folder(_)))
        .count();
    assert_eq!(folders, 5_000);
    assert!(matches!(bundle.items.last(), Some(Item::Request(r)) if r.name == "kept"));
    assert!(reported(&bundle, "more than 5,000 folders"));
}
