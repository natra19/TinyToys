use super::*;
use crate::model::{
    ApiKeyPlacement, BodyField, Capture, CaptureKeep, CaptureSource, ClientAuthentication,
    Collection, Environment, FieldValue, HttpVersion, OAuth2, OAuthGrant, SecretValue, TextBody,
    Variable, VariableValue,
};
use crate::store::files::{FileError, literal_secret_headers, parse, render_new, render_update};

const HAND_WRITTEN: &str = r#"# Books of the shop
format = 1
name = "List books"   # the title
method = "GET"
url = "https://example.test/books"
x_owner = "me"

# accepted kinds
[[headers]]
name = "Accept"
value = "application/json" # only json
x_note = 'kept'

# tracing
[[headers]]
name   = "X-Trace"
value  = "1"

[auth]
type = "bearer"   # from the login
token = "{{token}}"
x_extra = 1

[x_table]
anything = [1, 2]
"#;

fn read(bytes: &[u8]) -> Request {
    parse::<Request>(bytes, "stem").expect("parse").model
}

fn updated(old: &str, change: impl FnOnce(&mut Request)) -> String {
    let mut request = read(old.as_bytes());
    change(&mut request);
    let bytes = render_update(old.as_bytes(), &request, "stem")
        .expect("update")
        .expect("changed");
    assert_eq!(read(&bytes), request);
    String::from_utf8(bytes).expect("utf-8")
}

fn every_auth() -> Vec<Auth> {
    let stored = SecretValue::Stored("0123456789abcdef".to_owned());
    let template = SecretValue::Template("{{token}}".to_owned());
    vec![
        Auth::Inherit,
        Auth::None,
        Auth::Basic {
            user_name: "a".to_owned(),
            password: stored.clone(),
        },
        Auth::Digest {
            user_name: "a".to_owned(),
            password: template.clone(),
        },
        Auth::Bearer {
            token: template.clone(),
        },
        Auth::ApiKey {
            name: "X-Key".to_owned(),
            value: stored.clone(),
            placement: ApiKeyPlacement::Query,
        },
        Auth::OAuth2(OAuth2 {
            grant: OAuthGrant::ClientCredentials,
            authorization_url: "https://a.test/auth".to_owned(),
            token_url: "https://a.test/token".to_owned(),
            client_id: "id".to_owned(),
            client_secret: stored.clone(),
            scope: "read".to_owned(),
            client_authentication: ClientAuthentication::Body,
            redirect_port: Some(8080),
        }),
        Auth::Aws {
            access_key: template,
            secret_key: stored,
            session_token: SecretValue::default(),
            region: "r".to_owned(),
            service: "s".to_owned(),
        },
        Auth::ClientCert,
    ]
}

fn every_body() -> Vec<Body> {
    let typed = TextBody {
        text: "{\n  \"a\": 'b'''\r\n}\t\\".to_owned(),
        content_type: Some("application/problem+json".to_owned()),
    };
    let fields = vec![
        BodyField {
            name: "a".to_owned(),
            value: FieldValue::Text("1".to_owned()),
            content_type: None,
            enabled: false,
        },
        BodyField {
            name: "f".to_owned(),
            value: FieldValue::File("files/a.png".to_owned()),
            content_type: Some("image/png".to_owned()),
            enabled: true,
        },
    ];
    vec![
        Body::None,
        Body::Json(typed.clone()),
        Body::Text(TextBody::default()),
        Body::Xml(typed),
        Body::Form(fields.clone()),
        Body::Multipart(fields),
        Body::Multipart(Vec::new()),
        Body::File {
            file: "a.bin".to_owned(),
            content_type: None,
        },
        Body::Graphql {
            query: "query {\n  a\n}".to_owned(),
            variables: "{}".to_owned(),
        },
    ]
}

#[test]
fn every_kind_of_request_round_trips_through_a_new_file() {
    let mut full = request("Full \"quoted\"\nsecond line");
    full.description = "line one\nline two".to_owned();
    full.skip_headers = vec!["User-Agent".to_owned()];
    full.params = vec![Row {
        enabled: false,
        ..row("q", "1")
    }];
    full.headers = vec![row("A", "x\u{1}y\rz"), row("A", "")];
    full.settings = RequestSettings {
        timeout_ms: Some(1000),
        follow_redirects: Some(false),
        http_version: HttpVersion::Http11,
    };
    full.captures = vec![Capture {
        from: CaptureSource::Json,
        path: "$.a".to_owned(),
        variable: "a".to_owned(),
        secret: true,
        keep: CaptureKeep::OnThisPc,
    }];
    for (auth, body) in every_auth().into_iter().zip(every_body()) {
        full.auth = auth;
        full.body = body;
        let bytes = render_new(&full).expect("render");
        assert_eq!(read(&bytes), full, "{}", String::from_utf8_lossy(&bytes));
        assert!(!bytes.windows(2).any(|pair| pair == b"\r\n"));
    }
}

#[test]
fn collections_folders_and_environments_round_trip() {
    let variables = vec![
        Variable {
            name: "a".to_owned(),
            value: VariableValue::Plain("1".to_owned()),
        },
        Variable {
            name: "s".to_owned(),
            value: VariableValue::Secret,
        },
    ];
    let collection = Collection {
        format: 1,
        id: "id".to_owned(),
        name: "C".to_owned(),
        order: vec!["b.toml".to_owned()],
        auth: Auth::None,
        headers: vec![row("A", "1")],
        variables: variables.clone(),
    };
    let bytes = render_new(&collection).expect("render");
    assert_eq!(
        parse::<Collection>(&bytes, "").expect("parse").model,
        collection
    );

    let environment = Environment {
        format: 1,
        name: "local".to_owned(),
        variables,
    };
    let bytes = render_new(&environment).expect("render");
    assert_eq!(
        parse::<Environment>(&bytes, "").expect("parse").model,
        environment
    );
    assert!(!String::from_utf8_lossy(&bytes).contains("value = \"\""));
}

#[test]
fn an_unchanged_save_writes_nothing() {
    for file in [
        HAND_WRITTEN.to_owned(),
        HAND_WRITTEN.replace('\n', "\r\n"),
        format!("\u{feff}{HAND_WRITTEN}"),
        "format = 1\nurl = 'x'\nheaders = [{ name = \"a\", value = \"b\" }]\n".to_owned(),
    ] {
        let request = read(file.as_bytes());
        let update = render_update(file.as_bytes(), &request, "stem").expect("update");
        assert!(update.is_none());
    }
}

#[test]
fn a_change_touches_only_its_own_line() {
    let changed = updated(HAND_WRITTEN, |request| {
        request.headers[0].value = "text/plain".to_owned();
    });
    assert_eq!(
        changed,
        HAND_WRITTEN.replace("\"application/json\" #", "\"text/plain\" #")
    );
}

#[test]
fn rows_keep_their_comments_and_unknown_keys_when_reordered_added_and_removed() {
    let changed = updated(HAND_WRITTEN, |request| {
        request.headers.reverse();
        request.headers.push(row("New", "n"));
    });
    let tracing = changed.find("# tracing").expect("comment");
    let kinds = changed.find("# accepted kinds").expect("comment");
    let new = changed.find("\"New\"").expect("new row");
    assert!(tracing < kinds && kinds < new, "{changed}");
    for kept in [
        "x_note = 'kept'",
        "x_owner",
        "x_extra = 1",
        "[x_table]",
        "name   =",
    ] {
        assert!(changed.contains(kept), "{kept} in {changed}");
    }

    let removed = updated(HAND_WRITTEN, |request| {
        request.headers.remove(0);
    });
    assert!(!removed.contains("accepted kinds"));
    assert!(removed.contains("# tracing"));
}

#[test]
fn another_auth_kind_drops_its_old_fields_but_not_unknown_ones() {
    let changed = updated(HAND_WRITTEN, |request| {
        request.auth = Auth::Basic {
            user_name: "u".to_owned(),
            password: SecretValue::Stored("00000000000000aa".to_owned()),
        };
    });
    assert!(!changed.contains("{{token}}"));
    assert!(changed.contains("x_extra = 1"));
    assert!(changed.contains("password = { secret = \"00000000000000aa\" }"));
}

#[test]
fn crlf_and_the_byte_order_mark_are_kept_and_cr_in_a_value_is_escaped() {
    let file = format!("\u{feff}{}", HAND_WRITTEN.replace('\n', "\r\n"));
    let changed = updated(&file, |request| {
        request.description = "a\r\nb".to_owned();
    });
    assert!(changed.starts_with('\u{feff}'));
    assert!(changed.contains("\\r"));
    assert!(!changed.replace("\r\n", "").contains(['\r', '\n']));
    assert_eq!(read(changed.as_bytes()).description, "a\r\nb");
}

#[test]
fn several_lines_are_written_literally_when_possible() {
    let mut literal = request("a");
    literal.body = Body::Text(TextBody {
        text: "a \"b\" \\n\nc".to_owned(),
        content_type: None,
    });
    let bytes = render_new(&literal).expect("render");
    assert!(String::from_utf8_lossy(&bytes).contains("text = '''\na \"b\" \\n\nc'''"));

    literal.body = Body::Text(TextBody {
        text: "ends\nwith'".to_owned(),
        content_type: None,
    });
    let bytes = render_new(&literal).expect("render");
    assert!(String::from_utf8_lossy(&bytes).contains("\"\"\""));
    assert_eq!(read(&bytes), literal);
}

#[test]
fn a_broken_file_names_line_and_column_and_is_not_rewritten() {
    for (file, line) in [
        ("format = 1\nurl = \n", 2),
        ("format = 1\n\n  url = 5\n", 3),
        ("format = 1\n[auth]\ntype = \"ntlm\"\n", 3),
        ("url = 'x'\n", 1),
    ] {
        let Err(FileError::Invalid { line: found, .. }) = parse::<Request>(file.as_bytes(), "")
        else {
            panic!("{file}");
        };
        assert_eq!(found, line, "{file}");
        let meant = request("x");
        assert!(render_update(file.as_bytes(), &meant, "").is_err());
    }
}

#[test]
fn errors_do_not_show_the_content() {
    let file = "format = 1\npassword = \"marker-5d1\nurl = 3\n";
    let error = parse::<Request>(file.as_bytes(), "").expect_err("broken");
    assert!(!format!("{error:?} {error}").contains("marker-5d1"));
}

#[test]
fn a_newer_file_is_shown_but_never_written() {
    let file = "format = 9\nname = \"n\"\nurl = \"https://x.test\"\n[auth]\ntype = \"bearer\"\n";
    let parsed = parse::<Request>(file.as_bytes(), "").expect("readable");
    assert_eq!(parsed.newer, Some(9));
    assert!(matches!(
        render_update(file.as_bytes(), &parsed.model, ""),
        Err(FileError::Newer(9))
    ));
    let unknown = "format = 9\n[auth]\ntype = \"new-kind\"\n";
    assert!(matches!(
        parse::<Request>(unknown.as_bytes(), ""),
        Err(FileError::Newer(9))
    ));
}

#[test]
fn a_literal_secret_is_never_put_into_a_file() {
    let mut new = request("a");
    new.auth = Auth::Bearer {
        token: SecretValue::Template("marker-literal".to_owned()),
    };
    assert_eq!(
        render_new(&new).expect_err("refused"),
        FileError::LiteralSecret
    );
    assert_eq!(
        render_update(HAND_WRITTEN.as_bytes(), &new, "").expect_err("refused"),
        FileError::LiteralSecret
    );

    // One a hand wrote stays, also when something else is saved.
    let by_hand = HAND_WRITTEN.replace("{{token}}", "literal-by-hand");
    let changed = updated(&by_hand, |request| request.url.push('x'));
    assert!(changed.contains("literal-by-hand"));
}

#[test]
fn header_rows_with_literal_credentials_are_named() {
    let headers = [
        row("Authorization", "Bearer abc"),
        row("cookie", "{{session}}"),
        row("X-Api-Key", ""),
        row("Accept", "a"),
    ];
    assert_eq!(literal_secret_headers(&headers), ["Authorization"]);
}

#[test]
fn inline_forms_written_by_hand_can_be_changed() {
    let file = "format = 1\nheaders = [{ name = \"a\", value = \"b\" }] # inline\n\
                auth = { type = \"bearer\", token = \"{{t}}\" }\nbody = { type = \"form\" }\n";
    let changed = updated(file, |request| {
        request.headers.push(row("c", "d"));
        request.auth = Auth::None;
        request.body = every_body().swap_remove(4);
        request.settings.timeout_ms = Some(5);
    });
    assert!(changed.contains("format = 1"));
}

#[test]
fn a_table_that_goes_away_keeps_unknown_keys() {
    let changed = updated(HAND_WRITTEN, |request| request.auth = Auth::Inherit);
    assert!(changed.contains("x_extra = 1"), "{changed}");
    assert!(!changed.contains("{{token}}"));

    let settings = "format = 1\n[settings]\ntimeout_ms = 5\n";
    let changed = updated(settings, |request| request.settings.timeout_ms = None);
    assert!(!changed.contains("settings"), "{changed}");
}
