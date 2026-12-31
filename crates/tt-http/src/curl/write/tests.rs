use super::*;
use crate::assemble::{Wire, WireBody, assemble};
use crate::curl::parse::parse;
use crate::model::{
    Body, BodyField, FORMAT, FieldValue, Request, RequestSettings, Row, SecretValue, TextBody,
};
use crate::vars::{Dynamic, Origin, Value, Variables};

mod real_curl;

const SHELLS: [Shell; 3] = [Shell::Bash, Shell::Cmd, Shell::PowerShell];

/// Values that try to leave their argument.
const HOSTILE: [&str; 22] = [
    "plain",
    "\"",
    "'",
    "a\\",
    "a\\\"b\\\\",
    "$(echo INJECTED)",
    "`echo INJECTED`",
    "%PATH%",
    "%PATH:~0,1%",
    "100% & echo INJECTED %",
    "^",
    "a^\"&echo INJECTED&^\"b",
    "\" & echo INJECTED & \"",
    "' ; echo INJECTED ; '",
    "| more > x < y ()",
    "-o",
    "@/etc/passwd",
    "{{",
    "line1\nline2",
    "a\n\n&echo INJECTED\n",
    "!PATH!",
    "Tiếng Việt 😀 \u{ff02} \r\t\u{1b}[31m\u{85}",
];

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

fn request(method: &str, url: &str, headers: Vec<Row>, body: Body) -> Request {
    Request {
        format: FORMAT,
        name: String::new(),
        method: method.to_owned(),
        url: url.to_owned(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers,
        auth: Auth::None,
        body,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

fn with_input<T>(request: &Request, variables: &Variables, run: impl Fn(&Input) -> T) -> T {
    let dynamic = Dynamic::new(0, [1; 20]);
    run(&Input {
        request,
        collection: None,
        folders: &[],
        variables,
        dynamic: &dynamic,
        stored_secret: &|_| Some("stored-value".to_owned()),
        cookies: &|_| None,
        user_agent: "TinyToys/1",
        boundary: "b",
    })
}

fn options(shell: Shell, include_secrets: bool) -> Options<'static> {
    Options {
        shell,
        include_secrets,
        follow_redirects: false,
        insecure: false,
        oauth_token: None,
    }
}

fn curl(request: &Request, variables: &Variables, options: &Options) -> Result<Curl, WriteError> {
    with_input(request, variables, |input| write(input, options))
}

/// A variable is a literal here, so `{{` in a hostile value stays text.
fn hostile_request(value: &str) -> (Request, Variables) {
    let mut variables = Variables::default();
    variables.insert(Origin::Globals, "h", Value::Literal(value.to_owned()));
    let body = Body::Json(TextBody {
        text: "{{h}}".to_owned(),
        content_type: None,
    });
    let header = value.replace(['\r', '\n'], " ");
    variables.insert(Origin::Globals, "line", Value::Literal(header));
    let headers = vec![row("X-Value", "a {{line}} z")];
    let request = request("POST", "https://example.com/p?q={{h}}", headers, body);
    (request, variables)
}

type Shown = (String, String, Vec<(String, String)>, String);

fn shown(wire: &Wire) -> Shown {
    let mut headers: Vec<(String, String)> = wire
        .headers
        .iter()
        .map(|h| (h.name.expose().to_owned(), h.value.expose().to_owned()))
        .collect();
    headers.sort();
    let body = match &wire.body {
        WireBody::Text(text) => text.expose().to_owned(),
        other => format!("{other:?}"),
    };
    let url = wire.url.full().expose().to_owned();
    (wire.method.clone(), url, headers, body)
}

fn assembled(request: &Request, variables: &Variables) -> Shown {
    with_input(request, variables, |input| shown(&assemble(input).unwrap()))
}

#[test]
fn hostile_values_survive_writing_and_reading() {
    for value in HOSTILE {
        for shell in SHELLS {
            let (request, variables) = hostile_request(value);
            let written = curl(&request, &variables, &options(shell, true));
            // The values a shell must refuse.
            let refused = match shell {
                Shell::Bash => value.contains('\u{1b}') && !value.is_ascii(),
                Shell::Cmd => !value.is_ascii() || value.contains(['!', '\r', '\t', '\u{1b}']),
                Shell::PowerShell => value.contains('\u{1b}'),
            };
            if refused {
                assert!(
                    matches!(written, Err(WriteError::Quote { .. })),
                    "{value:?}"
                );
                continue;
            }
            let text = written.unwrap().text;
            let parsed = parse(&text).unwrap();
            assert_eq!(parsed.shell, shell, "{value:?}\n{text}");
            assert_eq!(
                assembled(&parsed.request, &Variables::default()),
                assembled(&request, &variables),
                "{shell:?} {value:?}\n{text}"
            );
        }
    }
}

#[test]
fn a_nul_is_refused_in_every_shell() {
    let (request, variables) = hostile_request("a\0b");
    for shell in SHELLS {
        assert!(curl(&request, &variables, &options(shell, true)).is_err());
    }
}

#[test]
fn form_and_multipart_survive_writing_and_reading() {
    let field = |name: &str, value, content_type: Option<&str>| BodyField {
        name: name.to_owned(),
        value,
        content_type: content_type.map(str::to_owned),
        enabled: true,
    };
    let text = |t: &str| FieldValue::Text(t.to_owned());
    let form = Body::Form(vec![field("a b", text("&=+%\"'"), None)]);
    let multipart = Body::Multipart(vec![
        field("t", text("@x;type=y"), None),
        field(
            "u",
            text("<\"q\";headers=@h\\"),
            Some("text/plain; charset=utf-8"),
        ),
        field("f", FieldValue::File("C:\\a \"b\";c,d".to_owned()), None),
    ]);
    for body in [form, multipart] {
        for shell in SHELLS {
            let request = request("POST", "https://example.com/", Vec::new(), body.clone());
            let variables = Variables::default();
            let text = curl(&request, &variables, &options(shell, true))
                .unwrap()
                .text;
            let parsed = parse(&text).unwrap().request;
            assert_eq!(parsed.body, body, "{text}");
        }
    }
}

#[test]
fn a_content_type_cannot_add_form_parameters() {
    let field = BodyField {
        name: "a".to_owned(),
        value: FieldValue::Text("v".to_owned()),
        content_type: Some("text/plain;headers=@secret".to_owned()),
        enabled: true,
    };
    let request = request(
        "POST",
        "https://example.com/",
        Vec::new(),
        Body::Multipart(vec![field]),
    );
    let written = curl(
        &request,
        &Variables::default(),
        &options(Shell::Bash, false),
    );
    assert!(matches!(written, Err(WriteError::Curl(_))));
}

#[test]
fn secrets_stay_as_names_unless_asked_for() {
    let mut variables = Variables::default();
    variables.insert(Origin::Globals, "token", Value::Secret("s3cr3t".to_owned()));
    variables.insert(
        Origin::Globals,
        "host",
        Value::Template("example.com".to_owned()),
    );
    let headers = vec![
        row("Authorization", "Bearer {{token}}"),
        row("X-Api-Key", "typed-literal"),
    ];
    let mut request = request(
        "GET",
        "https://{{host}}/?t={{token}}&password=typed-too",
        headers,
        Body::None,
    );
    let hidden = curl(&request, &variables, &options(Shell::Bash, false)).unwrap();
    assert!(!hidden.has_secret);
    assert_eq!(
        hidden.text,
        "curl 'https://example.com/?t={{token}}&password={{secret}}' \\\n  -g \\\n  \
         -H 'Authorization: Bearer {{token}}' \\\n  -H 'X-Api-Key: {{secret}}' \\\n  \
         --compressed"
    );
    let open = curl(&request, &variables, &options(Shell::Bash, true)).unwrap();
    assert!(open.has_secret && open.text.contains("Bearer s3cr3t"));

    request.auth = Auth::Basic {
        user_name: "ann".to_owned(),
        password: SecretValue::Stored("0123456789abcdef".to_owned()),
    };
    request.headers.clear();
    let hidden = curl(&request, &variables, &options(Shell::Cmd, false)).unwrap();
    assert!(
        hidden.text.contains("-u ^\"ann:{{secret}}^\""),
        "{}",
        hidden.text
    );
    assert!(!hidden.text.contains("stored"));
    let open = curl(&request, &variables, &options(Shell::Bash, true)).unwrap();
    assert!(
        open.has_secret && open.text.contains("-u 'ann:stored-value'"),
        "{}",
        open.text
    );
}

#[test]
fn redirects_are_not_followed_with_a_secret_header() {
    let request = request(
        "GET",
        "https://example.com/",
        vec![row("Cookie", "a=1")],
        Body::None,
    );
    let follow = Options {
        follow_redirects: true,
        ..options(Shell::Bash, true)
    };
    let written = curl(&request, &Variables::default(), &follow).unwrap();
    assert!(!written.text.contains("-L"));
    assert_eq!(written.warnings, [Warning::RedirectsOff]);
}
