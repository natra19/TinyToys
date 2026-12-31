//! No trace of this app may reach a server: every kind of request is sent to a loopback
//! server and the raw bytes are searched for its name.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use tt_core::settings::HttpClient as Stored;
use tt_http::assemble::{Input, USER_AGENT};
use tt_http::auth::loopback::Listener;
use tt_http::auth::oauth::{Client, Flow};
use tt_http::model::{
    ApiKeyPlacement, Auth, Body, BodyField, FieldValue, OAuth2, OAuthGrant, SecretValue, TextBody,
};
use tt_http::store::local::LocalProxy;
use tt_http::vars::Dynamic;
use tt_win::http::{Cancel, Certificates, Proxy};

use super::exchange::{Settings, run};
use super::token::{Route, send as send_token};
use super::transport::Windows;
use crate::adapters;
use crate::request::Draft;
use crate::request::curl::command;
use crate::request::prepare::{Scope, prepare};
use crate::trust::files::Ready;

fn reply(status: &str, headers: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: 2\r\nConnection: close\r\n\r\nok")
}

fn whole(read: &[u8]) -> bool {
    let text = String::from_utf8_lossy(read);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .and_then(|l| l.parse::<usize>().ok());
    length.is_none_or(|length| body.len() >= length)
}

/// Answers one connection per reply and keeps what each one sent.
fn server(replies: Vec<String>) -> (u16, thread::JoinHandle<Vec<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
    let port = listener.local_addr().expect("address").port();
    let handle = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().expect("a connection");
                let mut read = Vec::new();
                let mut buffer = [0; 4096];
                while !whole(&read) {
                    let n = stream.read(&mut buffer).expect("request");
                    if n == 0 {
                        break;
                    }
                    read.extend_from_slice(&buffer[..n]);
                }
                stream.write_all(reply.as_bytes()).expect("reply");
                read
            })
            .collect()
    });
    (port, handle)
}

fn check(what: &str, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes).to_lowercase();
    assert!(!text.contains("tinytoys"), "{what}: {text}");
    assert!(!text.contains(env!("CARGO_PKG_VERSION")), "{what}: {text}");
}

fn draft(port: u16) -> Draft {
    let mut draft = Draft::default();
    draft.request.url = format!("http://127.0.0.1:{port}/a");
    draft.local.proxy = Some(LocalProxy::None);
    draft
}

fn secret(text: &str) -> SecretValue {
    SecretValue::Template(text.into())
}

fn requests(draft_of: &dyn Fn(&mut Draft), replies: Vec<String>, what: &str) {
    let folder = tempfile::tempdir().expect("folder");
    let count = replies.len();
    let (port, handle) = server(replies);
    let mut draft = draft(port);
    draft_of(&mut draft);
    let mut prepared = match prepare(&draft, &Stored::default(), &Scope::default(), false) {
        Ok(prepared) => prepared,
        Err(refusal) => panic!("{what}: {refusal:?}"),
    };
    // the window opens the files before it sends
    let file = match &draft.request.body {
        Body::File { file, .. } => Some(file.clone()),
        Body::Multipart(fields) => fields.iter().find_map(|f| match &f.value {
            FieldValue::File(path) => Some(path.clone()),
            FieldValue::Text(_) => None,
        }),
        _ => None,
    };
    if let Some(path) = file {
        prepared.files.push(Ready {
            file: std::fs::File::open(&path).expect("file"),
            length: std::fs::metadata(&path).expect("length").len(),
            path: path.into(),
        });
    }
    let settings = Settings {
        tmp: folder.path().join("tmp"),
        limit: tt_http::decode::MAX_DECODED,
        watch: Default::default(),
        trace: Default::default(),
    };
    let transport = Windows::default();
    let result = run(
        &transport,
        &prepared,
        &settings,
        &Cancel::new(),
        &|_| {},
        &|_| false,
    );
    if let Err(failure) = &result {
        panic!(
            "{what}: {}",
            crate::response::errors::describe(failure, 30).sentence
        );
    }
    let sent = handle.join().expect("server");
    assert_eq!(sent.len(), count, "{what}");
    for bytes in sent {
        check(what, &bytes);
        let agent = format!("User-Agent: {USER_AGENT}\r\n");
        assert!(String::from_utf8_lossy(&bytes).contains(&agent), "{what}");
    }
}

fn once(draft_of: impl Fn(&mut Draft), what: &str) {
    requests(&draft_of, vec![reply("200 OK", "")], what);
}

fn post(draft: &mut Draft, body: Body) {
    "POST".clone_into(&mut draft.request.method);
    draft.request.body = body;
}

fn text(text: &str) -> TextBody {
    TextBody {
        text: text.into(),
        content_type: None,
    }
}

fn field(name: &str, value: FieldValue) -> BodyField {
    BodyField {
        name: name.into(),
        value,
        enabled: true,
        content_type: None,
    }
}

#[test]
fn no_kind_of_body_names_the_app() {
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("upload.txt");
    std::fs::write(&file, "content").expect("file");
    let file = file.to_string_lossy().into_owned();
    once(|_| {}, "get");
    once(|d| post(d, Body::Json(text("{}"))), "json");
    once(|d| post(d, Body::Text(text("a"))), "text");
    once(|d| post(d, Body::Xml(text("<a/>"))), "xml");
    let form = vec![field("a", FieldValue::Text("1".into()))];
    once(|d| post(d, Body::Form(form.clone())), "form");
    let parts = vec![
        field("a", FieldValue::Text("1".into())),
        field("file", FieldValue::File(file.clone())),
    ];
    once(|d| post(d, Body::Multipart(parts.clone())), "multipart");
    let upload = || Body::File {
        file: file.clone(),
        content_type: None,
    };
    once(|d| post(d, upload()), "file");
    let graphql = || Body::Graphql {
        query: "{ a }".into(),
        variables: "{}".into(),
    };
    once(|d| post(d, graphql()), "graphql");
}

#[test]
fn no_sign_in_redirect_or_retry_names_the_app() {
    let auth = |auth: Auth| move |d: &mut Draft| d.request.auth = auth.clone();
    once(
        auth(Auth::Basic {
            user_name: "ann".into(),
            password: secret("pw"),
        }),
        "basic",
    );
    once(auth(Auth::Bearer { token: secret("t") }), "bearer");
    for placement in [ApiKeyPlacement::Header, ApiKeyPlacement::Query] {
        once(
            auth(Auth::ApiKey {
                name: "X-Key".into(),
                value: secret("k"),
                placement,
            }),
            "api key",
        );
    }
    once(
        auth(Auth::Aws {
            access_key: secret("AKIDEXAMPLE"),
            secret_key: secret("s"),
            session_token: secret(""),
            region: "eu-west-1".into(),
            service: "s3".into(),
        }),
        "aws",
    );
    let challenge = "WWW-Authenticate: Digest realm=\"r\", nonce=\"n\", qop=\"auth\"\r\n";
    requests(
        &auth(Auth::Digest {
            user_name: "ann".into(),
            password: secret("pw"),
        }),
        vec![reply("401 Unauthorized", challenge), reply("200 OK", "")],
        "digest",
    );
    requests(
        &|_| {},
        vec![
            reply("302 Found", "Location: /b\r\nSet-Cookie: s=1\r\n"),
            reply("200 OK", ""),
        ],
        "redirect",
    );
}

#[test]
fn no_token_request_browser_page_or_copied_command_names_the_app() {
    let (port, handle) = server(vec![reply("200 OK", ""), reply("200 OK", "")]);
    let oauth = OAuth2 {
        grant: OAuthGrant::ClientCredentials,
        authorization_url: String::new(),
        token_url: format!("http://127.0.0.1:{port}/token"),
        client_id: "id".into(),
        client_secret: secret("s"),
        scope: "a".into(),
        client_authentication: Default::default(),
        redirect_port: None,
    };
    let scope = Scope::default();
    let dynamic = Dynamic::new(adapters::now_ms(), adapters::random());
    let request = Draft::default().request;
    let boundary = adapters::boundary();
    let none = |_: &str| None;
    let cookies = |_: &tt_http::assemble::Url| None;
    let input = Input {
        request: &request,
        collection: None,
        folders: &[],
        variables: &scope.variables,
        dynamic: &dynamic,
        stored_secret: &none,
        cookies: &cookies,
        user_agent: USER_AGENT,
        boundary: &boundary,
    };
    let client = Client::new(&oauth, &input).expect("client");
    let wires = [
        client.client_credentials_request().expect("wire"),
        client.refresh_request("r").expect("wire"),
    ];
    for wire in &wires {
        let route = Route {
            proxy: Proxy::None,
            certificates: Certificates::default(),
            timeout: Duration::from_secs(10),
        };
        let answered = send_token(
            &Windows::default(),
            wire,
            route,
            &Cancel::new(),
            &Default::default(),
        );
        assert!(answered.is_ok());
    }
    for bytes in handle.join().expect("server") {
        check("token", &bytes);
    }

    // the page the browser gets back, and the address it is sent to
    let listener = Listener::bind(None).expect("port");
    let address = listener.redirect_uri();
    check("redirect address", address.as_bytes());
    let flow = Flow::new([7; 48], address.clone());
    let port: u16 = address
        .split([':', '/'])
        .find_map(|part| part.parse().ok().filter(|p| *p > 1024))
        .expect("port");
    let state = flow.state.clone();
    let waiting = thread::spawn(move || listener.wait(&state, Duration::from_secs(10)));
    let path = address.split_once(&port.to_string()).expect("path").1;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    write!(
        stream,
        "GET {path}?code=c&state={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
        flow.state
    )
    .expect("ask");
    let mut page = Vec::new();
    stream.read_to_end(&mut page).expect("page");
    assert!(waiting.join().expect("listener").is_ok());
    check("browser page", &page);

    let mut draft = draft(1);
    post(
        &mut draft,
        Body::Multipart(vec![field("a", FieldValue::Text("1".into()))]),
    );
    for shell in [tt_http::curl::Shell::Bash, tt_http::curl::Shell::Cmd] {
        let copied = command(&draft, &scope, shell, true, true, None).expect("command");
        check("curl", copied.text.as_bytes());
    }
}
