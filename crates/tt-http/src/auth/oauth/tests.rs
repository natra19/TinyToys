use super::*;
use crate::auth::loopback::{Redirected, read_redirect};
use crate::mask::Secrets;
use crate::vars::{Dynamic, Value, Variables};

fn client(oauth: &OAuth2) -> Result<Client, OAuthError> {
    let request = Request {
        format: 1,
        name: String::new(),
        method: "GET".into(),
        url: String::new(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::None,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    };
    let mut variables = Variables::default();
    let origin = crate::vars::Origin::Globals;
    variables.insert(origin, "host", Value::Template("id.test".into()));
    Client::new(
        oauth,
        &Input {
            request: &request,
            collection: None,
            folders: &[],
            variables: &variables,
            dynamic: &Dynamic::new(0, [0; 20]),
            stored_secret: &|key| (key == "0123").then(|| "s3cr et&".to_owned()),
            cookies: &|_| Some("sid=1".into()),
            user_agent: "TinyToys/1",
            boundary: "b",
        },
    )
}

fn settings() -> OAuth2 {
    OAuth2 {
        grant: OAuthGrant::AuthorizationCode,
        authorization_url: "https://{{host}}/auth?tenant=a".into(),
        token_url: "https://{{host}}/token".into(),
        client_id: "my app".into(),
        client_secret: SecretValue::Stored("0123".into()),
        scope: "read write".into(),
        client_authentication: ClientAuthentication::BasicHeader,
        redirect_port: None,
    }
}

fn flow() -> Flow {
    Flow::new([9; 48], "http://127.0.0.1:5000/callback".into())
}

fn body(wire: &Wire) -> &str {
    match &wire.body {
        WireBody::Text(text) => text.expose(),
        _ => panic!("no body"),
    }
}

fn header<'a>(wire: &'a Wire, name: &str) -> Option<&'a str> {
    let found = wire.headers.iter().find(|h| h.is(name))?;
    Some(found.value.expose())
}

#[test]
fn pkce_of_rfc_7636_appendix_b() {
    let random = [
        116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37,
        77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121,
    ];
    let mut all = [1; 48];
    all[..32].copy_from_slice(&random);
    let flow = Flow::new(all, String::new());
    assert_eq!(flow.verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
    assert_eq!(
        flow.challenge(),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
    assert_eq!(flow.state.len(), 22);
}

#[test]
fn authorization_url_keeps_its_query() {
    let wire = client(&settings()).unwrap().authorization(&flow()).unwrap();
    let url = wire.url.full().expose().to_owned();
    assert!(url.starts_with("https://id.test/auth?tenant=a&response_type=code&client_id=my%20app"));
    assert!(url.contains("&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2Fcallback&"));
    assert!(url.contains("&scope=read%20write&state="));
    assert!(url.ends_with("&code_challenge_method=S256"));
    assert!(!url.contains("s3cr"));
}

#[test]
fn token_requests_and_their_secrets() {
    let client_of = client(&settings()).unwrap();
    let flow = flow();
    let wire = client_of.code_request(&flow, "the-code").unwrap();
    assert_eq!(wire.method, "POST");
    assert_eq!(wire.url.full().expose(), "https://id.test/token");
    // form-encoded before Base64 (RFC 6749 §2.3.1)
    let pair = STANDARD.encode("my+app:s3cr+et%26");
    assert_eq!(
        header(&wire, "Authorization"),
        Some(&*format!("Basic {pair}"))
    );
    assert!(header(&wire, "Cookie").is_none());
    assert_eq!(
        header(&wire, "Content-Type"),
        Some("application/x-www-form-urlencoded")
    );
    let text = body(&wire);
    assert!(text.starts_with("grant_type=authorization_code&code=the-code&redirect_uri=http%3A"));
    assert!(text.ends_with(&format!("&code_verifier={}", flow.verifier)));
    assert!(!text.contains("client_id"));
    assert_eq!(
        wire.used_secrets,
        [SecretUse::Auth {
            field: "client secret",
            key: "0123".into()
        }]
    );
    let shown = format!("{wire:?}");
    assert!(!shown.contains("s3cr"));
    for secret in [
        "s3cr et&",
        "the-code",
        flow.verifier.as_str(),
        pair.as_str(),
    ] {
        assert!(!shown.contains(secret), "{secret} shown");
        assert!(!wire.secrets.scrub(secret).contains(secret));
    }

    let mut in_body = settings();
    in_body.client_authentication = ClientAuthentication::Body;
    let wire = client(&in_body).unwrap().refresh_request("r/1").unwrap();
    assert!(header(&wire, "Authorization").is_none());
    assert_eq!(
        body(&wire),
        "grant_type=refresh_token&refresh_token=r%2F1&client_id=my+app&client_secret=s3cr+et%26"
    );

    let mut public = settings();
    public.grant = OAuthGrant::ClientCredentials;
    public.client_secret = SecretValue::default();
    let public = client(&public).unwrap();
    assert!(public.authorization(&flow).is_none());
    let wire = public.client_credentials_request().unwrap();
    assert_eq!(
        body(&wire),
        "grant_type=client_credentials&scope=read+write&client_id=my+app"
    );
}

#[test]
fn another_endpoint_has_other_tokens() {
    let key = client(&settings()).unwrap().token_key();
    let mut moved = settings();
    moved.token_url = "https://evil.test/token".into();
    let moved = client(&moved).unwrap();
    assert_ne!(moved.token_key(), key);
    assert_eq!(moved.token_origin().host, "evil.test");
    assert_eq!(client(&settings()).unwrap().token_key(), key);
}

#[test]
fn settings_that_cannot_work() {
    let mut oauth = settings();
    oauth.token_url = " ".into();
    assert_eq!(client(&oauth).err(), Some(OAuthError::Missing("token URL")));
    oauth = settings();
    oauth.authorization_url = "file:///c:/x".into();
    assert_eq!(
        client(&oauth).err(),
        Some(OAuthError::Request(AssembleError::Scheme))
    );
    oauth = settings();
    oauth.client_secret = SecretValue::Stored("ffff".into());
    assert!(client(&oauth).is_err());
}

#[test]
fn token_answers() {
    let none = Secrets::default();
    let ok = br#"{"access_token":"a.b-c","token_type":"bearer","expires_in":"3600","refresh_token":"r1"}"#;
    let tokens = Tokens::parse(200, ok, 1000, &none, None).unwrap();
    assert_eq!(tokens.expires_at, Some(4600));
    assert_eq!(tokens.refresh_token(), Some("r1"));
    let again = Tokens::from_records(&tokens.access_record(), tokens.refresh_token());
    assert_eq!(again, Some(tokens));

    let renewed = br#"{"access_token":"n"}"#;
    let tokens = Tokens::parse(200, renewed, 0, &none, Some("old")).unwrap();
    assert_eq!(
        (tokens.refresh_token(), tokens.expires_at),
        (Some("old"), None)
    );

    let mut secrets = Secrets::default();
    secrets.add("hunter2");
    let error = br#"{"error":"bad hunter2\r\nx"}"#;
    let shown = Tokens::parse(400, error, 0, &secrets, None).unwrap_err();
    assert_eq!(
        shown.to_string(),
        "The token request failed: 400 bad ••••••••x."
    );
    for (status, body) in [
        (200, &b"<html>"[..]),
        (200, br#"{"access_token":"a b"}"#),
        (200, br#"{"access_token":"a","token_type":"mac"}"#),
        (500, b""),
        (200, br#"{"access_token":"a","expires_in":-1.5e999}"#),
    ] {
        let _ = Tokens::parse(status, body, i64::MAX, &none, None);
    }
    let huge = br#"{"access_token":"a","expires_in":18446744073709551615}"#;
    assert!(Tokens::parse(200, huge, i64::MAX, &none, None).is_ok());
}

#[test]
fn when_to_refresh() {
    let none = Secrets::default();
    let tokens = |body: &[u8]| Tokens::parse(200, body, 0, &none, None).unwrap();
    let with = tokens(br#"{"access_token":"a","expires_in":100,"refresh_token":"r"}"#);
    assert_eq!(with.next(69), Next::Use);
    assert_eq!(with.next(70), Next::Refresh);
    assert_eq!(with.next(500), Next::Refresh);
    let without = tokens(br#"{"access_token":"a","expires_in":100}"#);
    assert_eq!(without.next(99), Next::Use);
    assert_eq!(without.next(100), Next::Expired);
    assert_eq!(
        TokenStatus::of(Some(&without), 0).to_string(),
        "Token expires in 1 min."
    );
    assert_eq!(TokenStatus::of(Some(&without), 100), TokenStatus::Expired);
    assert_eq!(TokenStatus::of(None, 0).to_string(), "No token.");
}

#[test]
fn redirect_needs_the_state() {
    assert!(matches!(
        read_redirect("code=abc%2B&state=S&iss=x", "S"),
        Some(Redirected::Code(code)) if code == "abc+"
    ));
    assert!(matches!(
        read_redirect("error=access_denied&state=S", "S"),
        Some(Redirected::Refused(error)) if error == "access_denied"
    ));
    for query in [
        "code=abc",
        "code=abc&state=T",
        "state=S",
        "code=&state=S",
        "code=a&code=b&state=S",
        "code=a&state=S&state=S",
        "",
    ] {
        assert!(read_redirect(query, "S").is_none(), "{query}");
    }
}

#[test]
fn a_secret_broken_by_junk_stays_masked() {
    let mut secrets = Secrets::default();
    secrets.add("s3cret-value");
    for error in [r"s3cr\u0001et-value", r"s3cr\u00e9et-value"] {
        let body = format!(r#"{{"error":"{error}"}}"#);
        let shown = Tokens::parse(400, body.as_bytes(), 0, &secrets, None).unwrap_err();
        assert!(!shown.to_string().contains("s3cr"), "{shown}");
    }
    // a secret that is not ASCII, echoed whole
    secrets.add("p\u{e4}ssword");
    let body = r#"{"error":"p\u00e4ssword"}"#.as_bytes();
    let shown = Tokens::parse(400, body, 0, &secrets, None).unwrap_err();
    assert!(!shown.to_string().contains("ssword"), "{shown}");
}

#[test]
fn missing_variables_of_the_client_reach_the_authorization_page() {
    let mut oauth = settings();
    oauth.client_id = "{{cid}}".into();
    oauth.scope = "{{sc}}".into();
    let client = client(&oauth).unwrap();
    let wire = client.authorization(&flow()).unwrap();
    assert_eq!(wire.missing, ["cid", "sc"]);
}

#[test]
fn lifetimes_in_other_number_forms() {
    let none = Secrets::default();
    let expiry = |value: &str| {
        let body = format!(r#"{{"access_token":"a","expires_in":{value}}}"#);
        Tokens::parse(200, body.as_bytes(), 1000, &none, None)
            .unwrap()
            .expires_at
    };
    for value in ["3600", "3600.0", "3.6e3", "3600.9", "\"3600\"", "\"3.6e3\""] {
        assert_eq!(expiry(value), Some(4600), "{value}");
    }
    assert_eq!(expiry("-1"), Some(1000), "negative is expired");
    assert_eq!(expiry("-3.5e2"), Some(1000));
    assert_eq!(expiry("1e300"), Some(1000 + 315_360_000));
    assert_eq!(expiry("\"soon\""), None);
    assert_eq!(expiry("\"NaN\""), None);
}

#[test]
fn the_access_token_is_a_use_the_caller_cannot_miss() {
    let none = Secrets::default();
    let body = br#"{"access_token":"tok-12345"}"#;
    let tokens = Tokens::parse(200, body, 0, &none, None).unwrap();
    let client = client(&settings()).unwrap();
    let key = client.token_key();
    let used = SecretUse::Auth {
        field: TOKEN_FIELD,
        key: key.clone(),
    };
    let mut wire = client.client_credentials_request().unwrap();
    wire.headers.retain(|h| !h.is("Authorization"));
    wire.used_secrets.clear();
    authorize(&mut wire, &tokens, &key).unwrap();
    authorize(&mut wire, &tokens, &key).unwrap();
    assert_eq!(header(&wire, "Authorization"), Some("Bearer tok-12345"));
    assert_eq!(wire.used_secrets, [used]);

    // a typed header wins, and then no token is used
    let mut typed = client.client_credentials_request().unwrap();
    typed.used_secrets.clear();
    authorize(&mut typed, &tokens, &key).unwrap();
    assert!(typed.used_secrets.is_empty());
}
