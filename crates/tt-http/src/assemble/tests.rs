use super::*;
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, FORMAT, FieldValue, RequestSettings, Row, SecretValue,
    TextBody,
};
use crate::vars::{Origin as Scope, SecretUse, Value};

const SECRET: &str = "s3cr3t value/+&=";

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.into(),
        value: value.into(),
        enabled: true,
    }
}

fn request(url: &str) -> Request {
    Request {
        format: FORMAT,
        name: "r".into(),
        method: "GET".into(),
        url: url.into(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::Inherit,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

fn collection(headers: Vec<Row>, auth: Auth) -> Collection {
    Collection {
        format: FORMAT,
        id: "id".into(),
        name: "api".into(),
        order: Vec::new(),
        auth,
        headers,
        variables: Vec::new(),
    }
}

fn folder(name: &str, headers: Vec<Row>, auth: Auth) -> Folder {
    Folder {
        format: FORMAT,
        name: name.into(),
        order: Vec::new(),
        auth,
        headers,
        variables: Vec::new(),
    }
}

fn variables(plain: &[(&str, &str)]) -> Variables {
    let mut set = Variables::default();
    for (name, value) in plain {
        set.insert(Scope::Globals, name, Value::Template((*value).into()));
    }
    set.insert(Scope::Globals, "secret", Value::Secret(SECRET.into()));
    set
}

fn run(
    request: &Request,
    collection: Option<&Collection>,
    folders: &[&Folder],
    set: &Variables,
) -> Result<Wire, AssembleError> {
    let dynamic = Dynamic::new(0, [0; 20]);
    assemble(&Input {
        request,
        collection,
        folders,
        variables: set,
        dynamic: &dynamic,
        stored_secret: &|key| (key == "0123").then(|| "stored-pass".to_owned()),
        cookies: &|url| (url.origin().host == "h.test").then(|| "sid=9".to_owned()),
        user_agent: "TinyToys/1",
        boundary: "XyZ",
    })
}

fn wire(request: &Request) -> Wire {
    run(request, None, &[], &variables(&[])).expect("assembles")
}

fn refused(request: &Request, set: &Variables) -> AssembleError {
    run(request, None, &[], set).expect_err("refused")
}

fn headers(wire: &Wire) -> Vec<(&str, &str)> {
    wire.headers
        .iter()
        .map(|h| (h.name.expose(), h.value.expose()))
        .collect()
}

fn header<'a>(wire: &'a Wire, name: &str) -> Option<&'a str> {
    wire.headers
        .iter()
        .find(|h| h.is(name))
        .map(|h| h.value.expose())
}

fn url(template: &str, plain: &[(&str, &str)]) -> Result<String, AssembleError> {
    run(&request(template), None, &[], &variables(plain))
        .map(|wire| wire.url.full().expose().to_owned())
}

#[test]
fn a_scheme_is_added_and_local_hosts_get_http() {
    for (typed, sent) in [
        ("example.com/a", "https://example.com/a"),
        ("localhost:3000", "http://localhost:3000/"),
        ("127.0.0.1/x?y", "http://127.0.0.1/x?y"),
        ("[::1]:8", "http://[::1]:8/"),
        ("localhost.evil.com", "https://localhost.evil.com/"),
        ("HTTP://A.com?q=1#frag", "HTTP://A.com/?q=1"),
        ("  a.com/x  ", "https://a.com/x"),
        ("a.com/?u=http://b", "https://a.com/?u=http://b"),
    ] {
        assert_eq!(url(typed, &[]).as_deref(), Ok(sent), "{typed}");
    }
}

#[test]
fn typed_text_is_not_normalised_beyond_what_cannot_be_sent() {
    let typed = "https://Ex.com:443/a/../b%2f%zz/é x?q=\"<>{}|^`&q=1&q=2+'";
    assert_eq!(
        url(typed, &[]).as_deref(),
        Ok("https://Ex.com:443/b%2f%zz/%C3%A9%20x?q=%22%3C%3E%7B%7D%7C%5E%60&q=1&q=2+'")
    );
}

#[test]
fn bad_urls_are_refused() {
    for (typed, error) in [
        ("ftp://a.com", AssembleError::Scheme),
        ("file:///c:/x", AssembleError::Scheme),
        ("https://u:p@a.com", AssembleError::UserInfo),
        (r"https://a.com\@b.com", AssembleError::UserInfo),
        (r"https://a.com\b", AssembleError::InvalidUrl),
        ("https://", AssembleError::InvalidUrl),
        ("", AssembleError::InvalidUrl),
        ("http:/a.com", AssembleError::InvalidUrl),
        ("https://a b.com", AssembleError::InvalidUrl),
        ("https://a.com:99999", AssembleError::InvalidUrl),
        ("https://a.com:8x", AssembleError::InvalidUrl),
        ("https://[::1]x", AssembleError::InvalidUrl),
        ("http://*:0/", AssembleError::InvalidUrl),
        ("http://*/x", AssembleError::InvalidUrl),
        ("https://a.com:0", AssembleError::InvalidUrl),
    ] {
        assert_eq!(url(typed, &[]), Err(error), "{typed}");
    }
}

#[test]
fn inserted_values_cannot_change_the_shape_of_the_url() {
    let set = [("v", "a?b#c&d=e/f")];
    assert_eq!(
        url("https://h/{{v}}?{{v}}={{v}}&k={{v}}", &set).as_deref(),
        Ok("https://h/a%3Fb%23c&d=e/f?a?b%23c%26d%3De/f=a?b%23c%26d=e/f&k=a?b%23c%26d=e/f")
    );
}

#[test]
fn a_base_url_at_the_start_is_untouched_and_opens_the_query() {
    let set = [("base", "http://h:1/api?k=1"), ("v", "x&y")];
    assert_eq!(
        url("{{base}}&z={{v}}", &set).as_deref(),
        Ok("http://h:1/api?k=1&z=x%26y")
    );
    assert_eq!(
        url("{{base}}", &[("base", "localhost")]).as_deref(),
        Ok("http://localhost/")
    );
}

#[test]
fn line_breaks_from_variables_cannot_split_the_request_line_or_the_host() {
    let set = [("v", "a\r\nX-Evil: 1\0")];
    assert_eq!(
        url("https://h/{{v}}?q={{v}}", &set).as_deref(),
        Ok("https://h/a%0D%0AX-Evil:%201%00?q=a%0D%0AX-Evil:%201%00")
    );
    assert_eq!(
        url("https://h{{v}}.com", &set),
        Err(AssembleError::InvalidUrl)
    );
    let mut bad = request("h");
    bad.method = "{{v}}".into();
    assert_eq!(refused(&bad, &variables(&set)), AssembleError::Method);
}

#[test]
fn line_breaks_from_variables_cannot_split_a_header() {
    let set = variables(&[("v", "a\r\nX-Evil: 1"), ("n", "b\0")]);
    for value in ["{{v}}", "{{n}}"] {
        let mut bad = request("h");
        bad.headers = vec![row("X-A", value)];
        assert_eq!(
            refused(&bad, &set),
            AssembleError::HeaderLineBreak("X-A".into())
        );
    }
    let mut bad = request("h");
    bad.headers = vec![row("{{v}}", "1")];
    assert!(matches!(refused(&bad, &set), AssembleError::HeaderName(_)));
    bad.headers.clear();
    bad.auth = Auth::Bearer {
        token: SecretValue::Template("{{v}}".into()),
    };
    assert_eq!(
        refused(&bad, &set),
        AssembleError::HeaderLineBreak("Authorization".into())
    );
    bad.auth = Auth::None;
    bad.body = Body::Text(TextBody {
        text: String::new(),
        content_type: Some("{{v}}".into()),
    });
    assert_eq!(
        refused(&bad, &set),
        AssembleError::HeaderLineBreak("Content-Type".into())
    );
}

#[test]
fn errors_never_show_a_secret() {
    let mut bad = request("h");
    bad.headers = vec![row("{{secret}}", "1")];
    let error = refused(&bad, &variables(&[]));
    assert_eq!(error.to_string(), "•••••••• is not a valid header name.");
    assert!(!format!("{error:?}").contains("s3cr3t"));
}

#[test]
fn refused_headers() {
    let twice = |name: &str| {
        let mut bad = request("h");
        bad.headers = vec![row(name, "1"), row(&name.to_uppercase(), "2")];
        refused(&bad, &variables(&[])).to_string()
    };
    assert_eq!(twice("Host"), "The header Host can be sent only once.");
    assert_eq!(
        twice("authorization"),
        "The header Authorization can be sent only once."
    );
    for name in ["content-length", "Transfer-Encoding"] {
        let mut bad = request("h");
        bad.headers = vec![row(name, "1")];
        assert!(matches!(
            refused(&bad, &variables(&[])),
            AssembleError::HeaderOwned(_)
        ));
    }
}

#[test]
fn method_rules() {
    let method = |typed: &str| {
        let mut request = request("h");
        request.method = typed.into();
        run(&request, None, &[], &variables(&[])).map(|w| w.method)
    };
    assert_eq!(method("post").as_deref(), Ok("POST"));
    assert_eq!(method("query").as_deref(), Ok("query"));
    assert_eq!(method("Purge").as_deref(), Ok("Purge"));
    assert_eq!(method("connect"), Err(AssembleError::Connect));
    for bad in ["", "GE T", "GET\r\n"] {
        assert_eq!(method(bad), Err(AssembleError::Method));
    }
}

#[test]
fn inherited_headers_order_replacement_and_skip_list() {
    let collection = collection(
        vec![row("A", "c1"), row("A", "c2"), row("B", "c"), row("D", "c")],
        Auth::None,
    );
    let outer = folder(
        "outer",
        vec![row("b", "outer"), row("C", "outer")],
        Auth::Inherit,
    );
    let mut off = row("A", "off");
    off.enabled = false;
    let inner = folder("inner", vec![row("C", "inner"), off], Auth::Inherit);
    let mut request = request("h.test");
    request.headers = vec![row("X", "1"), row("X", "2"), row("", "")];
    request.skip_headers = vec!["d".into(), "user-agent".into()];
    let folders = [&outer, &inner];
    let wire = run(&request, Some(&collection), &folders, &variables(&[])).expect("ok");
    assert_eq!(
        headers(&wire),
        [
            ("A", "c1"),
            ("A", "c2"),
            ("b", "outer"),
            ("C", "inner"),
            ("X", "1"),
            ("X", "2"),
            ("Cookie", "sid=9"),
            ("Accept-Encoding", ACCEPT_ENCODING),
        ]
    );
    let dimmed: Vec<_> = inherited_headers(Some(&collection), &folders, &request)
        .iter()
        .map(|h| (h.from, h.row.value.as_str()))
        .collect();
    assert_eq!(
        dimmed,
        [
            ("api", "c1"),
            ("api", "c2"),
            ("outer", "outer"),
            ("inner", "inner")
        ]
    );
}

#[test]
fn an_event_stream_is_not_offered_zstd() {
    let mut request = request("h.test");
    request.headers = vec![row("accept", "Text/Event-Stream")];
    let wire = run(&request, None, &[], &variables(&[])).expect("ok");
    assert!(headers(&wire).contains(&("Accept-Encoding", "gzip, deflate, br")));
}

#[test]
fn automatic_headers_come_last_and_typed_ones_replace_them() {
    let mut request = request("h.test");
    request.body = Body::Json(TextBody {
        text: "{\"a\": {{n}} }".into(),
        content_type: None,
    });
    let set = variables(&[("n", "1.50")]);
    let wire = run(&request, None, &[], &set).expect("ok");
    assert_eq!(
        headers(&wire),
        [
            ("Cookie", "sid=9"),
            ("Content-Type", "application/json"),
            ("User-Agent", "TinyToys/1"),
            ("Accept-Encoding", ACCEPT_ENCODING),
        ]
    );
    assert_eq!(wire.body, WireBody::Text(Marked::plain("{\"a\": 1.50 }")));

    request.headers = vec![
        row("cookie", "mine=1"),
        row("content-type", "a/b"),
        row("user-agent", "me"),
    ];
    let typed = run(&request, None, &[], &set).expect("ok");
    assert_eq!(typed.headers.len(), 4);
    assert_eq!(header(&typed, "Cookie"), Some("mine=1"));
}

#[test]
fn auth_is_inherited_from_the_nearest_level() {
    let bearer = |token: &str| Auth::Bearer {
        token: SecretValue::Template(token.into()),
    };
    let collection = collection(Vec::new(), bearer("from-collection"));
    let outer = folder("outer", Vec::new(), bearer("from-outer"));
    let inner = folder("inner", Vec::new(), Auth::Inherit);
    let mut request = request("h");
    let token = |request: &Request, folders: &[&Folder]| {
        let wire = run(request, Some(&collection), folders, &variables(&[])).expect("ok");
        header(&wire, "Authorization").map(str::to_owned)
    };
    assert_eq!(
        token(&request, &[&outer, &inner]).as_deref(),
        Some("Bearer from-outer")
    );
    assert_eq!(
        token(&request, &[&inner]).as_deref(),
        Some("Bearer from-collection")
    );
    assert_eq!(
        effective_auth(&request, &[&inner], Some(&collection)).1,
        Some("api")
    );
    request.auth = Auth::None;
    assert_eq!(token(&request, &[&outer]), None);
}

#[test]
fn basic_auth_of_rfc_7617() {
    let mut request = request("h");
    let basic = |user: &str, password: &str| Auth::Basic {
        user_name: user.into(),
        password: SecretValue::Template(password.into()),
    };
    request.auth = basic("Aladdin", "open sesame");
    let made = wire(&request);
    assert_eq!(
        header(&made, "Authorization"),
        Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
    );
    // Section 2.1: UTF-8.
    request.auth = basic("test", "123£");
    assert_eq!(
        header(&wire(&request), "Authorization"),
        Some("Basic dGVzdDoxMjPCow==")
    );
    request.auth = basic("a:b", "p");
    assert_eq!(
        refused(&request, &variables(&[])),
        AssembleError::UserNameColon
    );
}

#[test]
fn bearer_of_rfc_6750_and_a_stored_value() {
    let mut request = request("h");
    request.auth = Auth::Bearer {
        token: SecretValue::Template("mF_9.B5f-4.1JqM".into()),
    };
    assert_eq!(
        header(&wire(&request), "Authorization"),
        Some("Bearer mF_9.B5f-4.1JqM")
    );
    request.auth = Auth::Bearer {
        token: SecretValue::Stored("0123".into()),
    };
    let made = wire(&request);
    assert_eq!(header(&made, "Authorization"), Some("Bearer stored-pass"));
    assert_eq!(
        made.used_secrets,
        [SecretUse::Auth {
            field: "token",
            key: "0123".into()
        }]
    );
    request.auth = Auth::Bearer {
        token: SecretValue::Stored("gone".into()),
    };
    assert_eq!(
        refused(&request, &variables(&[])),
        AssembleError::NoStoredSecret("token")
    );
}

#[test]
fn a_typed_authorization_wins_and_the_secret_is_not_looked_up() {
    let mut request = request("h");
    request.headers = vec![row("authorization", "Mine")];
    request.auth = Auth::Bearer {
        token: SecretValue::Stored("gone".into()),
    };
    let made = wire(&request);
    assert_eq!(header(&made, "Authorization"), Some("Mine"));
    assert!(made.used_secrets.is_empty());
}

#[test]
fn api_key_in_header_and_query() {
    let mut request = request("h/p?a=1");
    let api_key = |placement| Auth::ApiKey {
        name: "X-Key".into(),
        value: SecretValue::Template("{{secret}}".into()),
        placement,
    };
    request.auth = api_key(ApiKeyPlacement::Header);
    let made = wire(&request);
    assert_eq!(header(&made, "X-Key"), Some(SECRET));
    assert_eq!(made.api_key_header, Some(Marked::plain("X-Key")));

    request.auth = api_key(ApiKeyPlacement::Query);
    let made = wire(&request);
    assert_eq!(
        made.url.full().expose(),
        "https://h/p?a=1&X-Key=s3cr3t%20value%2F%2B%26%3D"
    );
    assert_eq!(made.url.full().masked(), "https://h/p?a=1&X-Key=••••••••");
    request.url = "h/p?X-Key=typed".into();
    assert_eq!(
        wire(&request).url.full().expose(),
        "https://h/p?X-Key=typed"
    );
}

#[test]
fn deferred_auth_adds_its_header_in_the_place_of_auth() {
    let mut request = request("h");
    request.auth = Auth::Digest {
        user_name: "u".into(),
        password: SecretValue::Template("pw-digest".into()),
    };
    let mut made = wire(&request);
    assert!(matches!(made.deferred, Some(DeferredAuth::Digest { .. })));
    assert_eq!(header(&made, "Authorization"), None);
    made.add_auth_header("Authorization", Marked::plain("Digest abc"))
        .expect("added");
    assert_eq!(made.headers[0].source, HeaderSource::Signed);
    assert!(!format!("{made:?}").contains("Digest abc"));
    assert!(!format!("{made:?}").contains("pw-digest"));
    // A token added later is known with and without its scheme.
    let mut made = wire(&request);
    made.add_auth_header("Authorization", Marked::plain("Bearer tok-123"))
        .expect("added");
    assert_eq!(made.secrets.scrub("tok-123"), "••••••••");
}

#[test]
fn form_encoding_keeps_order_and_duplicates() {
    let field = |name: &str, value: &str| BodyField {
        name: name.into(),
        value: FieldValue::Text(value.into()),
        content_type: None,
        enabled: true,
    };
    let mut request = request("h");
    request.body = Body::Form(vec![
        field("a b", "{{secret}}"),
        field("a b", "é*-._~"),
        field("", ""),
    ]);
    let made = wire(&request);
    let WireBody::Text(body) = &made.body else {
        panic!("text");
    };
    assert_eq!(
        body.expose(),
        "a+b=s3cr3t+value%2F%2B%26%3D&a+b=%C3%A9*-._%7E"
    );
    assert_eq!(body.masked(), "a+b=••••••••&a+b=%C3%A9*-._%7E");
    assert_eq!(
        header(&made, "Content-Type"),
        Some("application/x-www-form-urlencoded")
    );
    request.body = Body::Form(vec![BodyField {
        value: FieldValue::File("f".into()),
        ..field("a", "")
    }]);
    assert_eq!(refused(&request, &variables(&[])), AssembleError::FormFile);
}

#[test]
fn graphql_is_json_with_the_variables_as_written() {
    let mut request = request("h");
    let graphql = |variables: &str| Body::Graphql {
        query: "query { a(k: \"{{secret}}\") }\n".into(),
        variables: variables.into(),
    };
    request.body = graphql("{\"n\": 1.50}");
    let made = wire(&request);
    let WireBody::Text(body) = &made.body else {
        panic!("text");
    };
    assert_eq!(
        body.expose(),
        r#"{"query":"query { a(k: \"s3cr3t value/+&=\") }\n","variables":{"n": 1.50}}"#
    );
    assert!(!body.masked().contains("s3cr3t"));
    request.body = graphql("{");
    assert_eq!(
        refused(&request, &variables(&[])),
        AssembleError::GraphqlVariables
    );
}

#[test]
fn multipart_and_file_keep_names_and_paths() {
    let mut request = request("h");
    request.body = Body::Multipart(vec![BodyField {
        name: "up".into(),
        value: FieldValue::File("dir/{{n}}.bin".into()),
        content_type: None,
        enabled: true,
    }]);
    let set = variables(&[("n", "a")]);
    let made = run(&request, None, &[], &set).expect("ok");
    assert_eq!(
        header(&made, "Content-Type"),
        Some("multipart/form-data; boundary=XyZ")
    );
    assert!(matches!(&made.body, WireBody::Multipart(parts)
        if parts[0].value == PartValue::File(Marked::plain("dir/a.bin"))));
    request.body = Body::File {
        file: "x".into(),
        content_type: None,
    };
    let made = wire(&request);
    assert_eq!(
        header(&made, "Content-Type"),
        Some("application/octet-stream")
    );
}

#[test]
fn missing_variables_are_listed_and_sent_as_written() {
    let mut request = request("{{base}}/x/{{id}}");
    request.headers = vec![row("X-A", "{{ who }}")];
    let made = wire(&request);
    assert_eq!(made.missing, ["base", "id", "who"]);
    assert_eq!(
        made.url.full().expose(),
        "https://{{base}}/x/%7B%7Bid%7D%7D"
    );
    assert_eq!(header(&made, "X-A"), Some("{{ who }}"));
}

#[test]
fn sent_and_debug_hide_every_form_of_a_secret() {
    let mut request = request("h.test/{{secret}}?q={{secret}}");
    request.method = "POST".into();
    request.headers = vec![
        row("X-S", "v={{secret}}"),
        row("Cookie", "session=literal-c"),
    ];
    request.auth = Auth::Basic {
        user_name: "user".into(),
        password: SecretValue::Template("{{secret}}".into()),
    };
    request.body = Body::Text(TextBody {
        text: "body {{secret}}".into(),
        content_type: None,
    });
    let made = wire(&request);
    let shown = crate::mask::sent(&made, "HTTP/1.1", 0);
    assert_eq!(shown.request_line, "POST /••••••••?q=•••••••• HTTP/1.1");
    assert_eq!(shown.body, "body ••••••••");
    let authorization = header(&made, "Authorization").expect("basic");
    let everything = format!("{shown:?} {made:?}");
    let encoded = authorization.trim_start_matches("Basic ");
    for leak in ["s3cr3t", "literal-c", encoded] {
        assert!(!everything.contains(leak), "{leak} in {everything}");
    }
    for echo in [
        SECRET,
        "s3cr3t%20value%2F%2B%26%3D",
        "s3cr3t%20value%2f%2b%26%3d",
        "s3cr3t+value%2F%2B%26%3D",
        "czNjcjN0IHZhbHVlLysmPQ==",
        encoded,
        "session=literal-c",
    ] {
        assert_eq!(
            made.secrets.scrub(&format!("<{echo}>")),
            "<••••••••>",
            "{echo}"
        );
    }
}

#[test]
fn a_large_sent_body_is_cut_at_a_character() {
    let mut request = request("h");
    request.body = Body::Text(TextBody {
        text: "é".repeat(600_000),
        content_type: None,
    });
    let shown = crate::mask::sent(&wire(&request), "HTTP/2", 0);
    assert!(shown.body_truncated);
    assert_eq!(shown.body.len(), 1024 * 1024);
}
