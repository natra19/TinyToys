use super::*;
use crate::model::{Auth, Body, FieldValue, Row, SecretValue, TextBody};

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

fn template(text: &str) -> SecretValue {
    SecretValue::Template(text.to_owned())
}

fn json(text: &str) -> Body {
    Body::Json(TextBody {
        text: text.to_owned(),
        content_type: None,
    })
}

#[test]
fn reads_a_chrome_bash_copy() {
    let parsed = parse(
        "curl 'https://api.example.com/v1/items?page=2' \\\n  -H 'accept: */*' \\\n  \
         -H 'authorization: Bearer invented.token' \\\n  -b 'sid=abc; theme=dark' \\\n  \
         -H 'content-type: application/json' \\\n  \
         --data-raw $'{\"note\":\"it\\'s\\nnew\\u0021\",\"e\":\"\\ud83d\\ude00\"}' \\\n  \
         --compressed",
    )
    .unwrap();
    let request = parsed.request;
    assert_eq!(parsed.shell, Shell::Bash);
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "https://api.example.com/v1/items?page=2");
    assert_eq!(
        request.headers,
        [row("accept", "*/*"), row("Cookie", "sid=abc; theme=dark")]
    );
    assert_eq!(
        request.auth,
        Auth::Bearer {
            token: template("invented.token")
        }
    );
    assert_eq!(request.body, json("{\"note\":\"it's\nnew!\",\"e\":\"😀\"}"));
    assert_eq!(parsed.left_out, []);
}

#[test]
fn reads_a_chrome_cmd_copy() {
    let parsed = parse(
        "curl ^\"https://example.com/a?x=1^&y=^%^20^\" ^\r\n  -X ^\"PUT^\" ^\r\n  \
         -H ^\"content-type: application/json^\" ^\r\n  \
         --data-raw ^\"^{^\\^\"a^\\^\":^\\^\"b^\\\\^\\^\"c^\\^\"^}^\"",
    )
    .unwrap();
    assert_eq!(parsed.shell, Shell::Cmd);
    assert_eq!(parsed.request.url, "https://example.com/a?x=1&y=%20");
    assert_eq!(parsed.request.method, "PUT");
    assert_eq!(parsed.request.body, json(r#"{"a":"b\"c"}"#));
    assert_eq!(parsed.left_out, [LeftOut::CmdLosesText]);
}

#[test]
fn reads_newlines_of_a_cmd_copy() {
    let parsed = parse("curl ^\"https://example.com^\" --data-raw ^\"a^\n\nb^\n\n^\n\nc^\"");
    let Body::Text(body) = typed(&parsed.unwrap().request.body) else {
        panic!("text body");
    };
    assert_eq!(body.text, "a\nb\n\nc");
}

/// Form-typed data that is not rows stays text.
fn typed(body: &Body) -> Body {
    match body {
        Body::Text(text) => Body::Text(text.clone()),
        other => other.clone(),
    }
}

#[test]
fn reads_short_bundles_and_equals_forms() {
    let parsed =
        parse("curl -skLXPATCH --header=X-A:1 -uann:pw --url=https://example.com -dk=v+w -d n=%26")
            .unwrap();
    let request = parsed.request;
    assert_eq!(request.method, "PATCH");
    assert!(parsed.insecure);
    assert_eq!(request.settings.follow_redirects, Some(true));
    assert_eq!(request.headers, [row("X-A", "1")]);
    assert_eq!(
        request.auth,
        Auth::Basic {
            user_name: "ann".to_owned(),
            password: template("pw")
        }
    );
    let Body::Form(fields) = request.body else {
        panic!("form");
    };
    assert_eq!(fields[0].value, FieldValue::Text("v w".to_owned()));
    assert_eq!(fields[1].value, FieldValue::Text("&".to_owned()));
}

#[test]
fn an_option_with_a_value_does_not_take_the_url_and_is_reported() {
    let parsed = parse("curl -o out.txt --max-time 5 --proxy http://p.example.com https://a.example.com --wat value -s").unwrap();
    assert_eq!(parsed.request.url, "https://a.example.com");
    let names: Vec<String> = parsed.left_out.iter().map(ToString::to_string).collect();
    assert_eq!(
        names,
        [
            "--output",
            "--max-time",
            "--proxy",
            "--wat",
            "--silent",
            "The value after an unknown option"
        ]
    );
}

#[test]
fn a_url_after_an_unknown_flag_is_still_found() {
    let parsed = parse("curl --wat https://a.example.com").unwrap();
    assert_eq!(parsed.request.url, "https://a.example.com");
}

#[test]
fn files_are_named_and_never_read() {
    let parsed = parse(
        "curl https://example.com -F 'f=@\"C:\\\\a b.png\";type=image/png' -F 'g=<notes.txt' \
         -H @headers.txt -b jar.txt",
    )
    .unwrap();
    let Body::Multipart(fields) = parsed.request.body else {
        panic!("multipart");
    };
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].value, FieldValue::File("C:\\a b.png".to_owned()));
    assert_eq!(fields[0].content_type.as_deref(), Some("image/png"));
    let files = ["headers.txt", "jar.txt", "notes.txt", "C:\\a b.png"];
    for file in files {
        assert!(parsed.left_out.contains(&LeftOut::File(file.to_owned())));
    }
}

#[test]
fn data_from_a_file_becomes_a_file_body() {
    let parsed = parse("curl https://example.com --data-binary @dump.bin").unwrap();
    assert!(matches!(parsed.request.body, Body::File { file, .. } if file == "dump.bin"));
}

#[test]
fn get_moves_data_into_the_query() {
    let parsed =
        parse("curl -G https://example.com/s#top --data-urlencode 'q=a b&c' -d n=1").unwrap();
    assert_eq!(parsed.request.method, "GET");
    assert_eq!(
        parsed.request.url,
        "https://example.com/s?q=a+b%26c&n=1#top"
    );
}

#[test]
fn nothing_is_expanded_and_the_rest_is_ignored() {
    let parsed = parse("$ curl \"https://example.com/$(id)\" -H X:`whoami` ; rm -rf /").unwrap();
    assert_eq!(parsed.request.url, "https://example.com/$(id)");
    assert_eq!(parsed.request.headers, [row("X", "`whoami`")]);
    assert_eq!(parsed.left_out, [LeftOut::Rest, LeftOut::NotExpanded]);
}

#[test]
fn credentials_of_the_url_move_to_auth() {
    let parsed = parse("curl 'https://ann:p%40ss@example.com/x' --digest").unwrap();
    assert_eq!(parsed.request.url, "https://example.com/x");
    assert_eq!(
        parsed.request.auth,
        Auth::Digest {
            user_name: "ann".to_owned(),
            password: template("p@ss")
        }
    );
}

#[test]
fn refuses_what_is_not_a_command() {
    assert_eq!(parse("Invoke-WebRequest x"), Err(ParseError::PowerShell));
    assert_eq!(
        parse("curl.exe https://a `\n -k"),
        Err(ParseError::PowerShell)
    );
    assert_eq!(parse("wget https://a"), Err(ParseError::NotCurl));
    assert_eq!(parse("curl -s"), Err(ParseError::NoUrl));
    assert_eq!(parse("curl 'https://a"), Err(ParseError::Unterminated));
}

#[test]
fn arbitrary_input_does_not_panic() {
    const PIECES: [&str; 40] = [
        "curl",
        " ",
        "'",
        "\"",
        "\\",
        "^",
        "$",
        "\n",
        "-",
        "--",
        "=",
        "@",
        ":",
        ";",
        "&",
        "%",
        "{",
        "}",
        "?",
        "#",
        "/",
        "é",
        "😀",
        "x",
        "u",
        "U",
        "c",
        "0",
        "7",
        "F",
        "H",
        "d",
        "b",
        "http://",
        "--data-urlencode",
        "--form",
        "--user",
        "--aws-sigv4",
        "<",
        ",",
    ];
    // Fixed seed, xorshift.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for _ in 0..30_000 {
        let mut text = String::from(if next(2) == 0 { "curl " } else { "curl ^\"" });
        for _ in 0..next(60) {
            text.push_str(PIECES[next(PIECES.len())]);
        }
        let _ = parse(&text);
    }
}
