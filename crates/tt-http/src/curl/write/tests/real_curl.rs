//! Runs written commands in the real shells with the real curl against a server of this test on
//! 127.0.0.1, and compares what arrives with the request. A command that a value injected would
//! create a canary file.

mod server;

use std::io::Write as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::assemble::{HeaderSource, Wire};
use server::{Received, Server};

const NO_WINDOW: u32 = 0x0800_0000;
const CANARY: &str = "CANARY";
const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
const PWSH: &str = r"C:\Program Files\PowerShell\7\pwsh.exe";

#[derive(Clone, Copy, Debug)]
enum Run {
    Bash,
    Cmd,
    /// The program, and whether the console input is set to UTF-8 with a byte order mark.
    PowerShell(&'static str, bool),
}

/// Values that would create the canary, and the text this app's user writes.
const ATTACKS: [&str; 16] = [
    "/etc/hosts",
    "＂ -o CANARY ＂",
    "100% %^PATH% %% x%",
    "a\\\\\"",
    "$env:PATH @( ) {0} #",
    "\t\r\u{b}x",
    "$(touch CANARY)",
    "`touch CANARY`",
    "' ; touch CANARY ; '",
    "\" & type nul > CANARY & \"",
    "%COMSPEC% /c type nul > CANARY",
    "'; New-Item CANARY; '",
    "\u{2018}; New-Item CANARY; \u{2019}",
    "\n'@\nNew-Item CANARY\n@'\n",
    "\u{2019}@ | Out-Null; New-Item CANARY",
    "Tiếng Việt có dấu: Nguyễn Đặng 😀👩‍👩‍👧 “x” \u{ff02}",
];

fn run(shell: Run, folder: &Path, command: &str) {
    let system = r"C:\Windows\System32";
    let (mut process, input) = match shell {
        Run::Bash => {
            let mut bash = Command::new(r"C:\Program Files\Git\usr\bin\bash.exe");
            bash.env(
                "PATH",
                r"C:\Program Files\Git\mingw64\bin;C:\Program Files\Git\usr\bin",
            );
            (bash, format!("{command}\n"))
        }
        Run::Cmd => {
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/d", "/q"]).env("PATH", system);
            (cmd, format!("{command}\n"))
        }
        Run::PowerShell(program, mark) => {
            let before = if mark {
                "[Console]::InputEncoding = [Text.Encoding]::UTF8\n"
            } else {
                ""
            };
            let script: Vec<u8> = format!("{before}{command}")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            let mut powershell = Command::new(program);
            powershell
                .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
                .arg(STANDARD.encode(script))
                .env("PATH", system);
            (powershell, String::new())
        }
    };
    for proxy in [
        "http_proxy",
        "HTTP_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        process.env_remove(proxy);
    }
    let mut child = process
        .current_dir(folder)
        // No `.curlrc` of the user.
        .env("CURL_HOME", folder)
        .env("HOME", folder)
        .env("NO_PROXY", "*")
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    child.wait().unwrap();
}

/// What differs between the request and what arrived; empty when nothing does.
fn differences(wire: &Wire, got: &Received, folder: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |what: &str, same: bool| {
        if !same {
            out.push(what.to_owned());
        }
    };
    check("method", got.method == wire.method);
    check("path", got.path == wire.url.target().expose());
    for header in &wire.headers {
        let name = header.name.expose();
        let replaced = header.source == HeaderSource::Auto
            && ["User-Agent", "Accept-Encoding", "Content-Type"].contains(&name);
        if !replaced {
            let value = header.value.expose().trim().as_bytes();
            check(name, got.header(name).is_some_and(|v| v == value));
        }
    }
    match &wire.body {
        WireBody::None => check("body", got.body.is_empty()),
        WireBody::Text(text) => check("body", got.body == text.expose().as_bytes()),
        WireBody::Multipart(parts) => {
            let received = got.parts();
            check("part count", received.len() == parts.len());
            for (part, received) in parts.iter().zip(&received) {
                check("part name", received.name == part.name.expose().as_bytes());
                let content = match &part.value {
                    crate::assemble::PartValue::Text(text) => text.expose().as_bytes().to_vec(),
                    crate::assemble::PartValue::File(path) => {
                        std::fs::read(folder.join(path.expose())).unwrap()
                    }
                };
                check("part content", received.content == content);
                if let Some(kind) = &part.content_type {
                    let kind = kind.expose().as_bytes();
                    check("part type", received.content_type.as_deref() == Some(kind));
                }
            }
        }
        WireBody::File { path } => {
            let content = std::fs::read(folder.join(path.expose())).unwrap();
            check("file body", got.body == content);
        }
    }
    out
}

fn cases(port: u16) -> Vec<(String, Request, Variables)> {
    let base = format!("http://127.0.0.1:{port}/p");
    let mut cases = Vec::new();
    for value in HOSTILE.iter().chain(&ATTACKS) {
        let (mut request, variables) = hostile_request(value);
        request.url = format!("{base}?q={{{{h}}}}");
        request.headers.push(row("X-Empty", ""));
        cases.push((format!("{value:?}"), request, variables));
    }
    let field = |name: &str, value, content_type: Option<&str>| BodyField {
        name: name.to_owned(),
        value,
        content_type: content_type.map(str::to_owned),
        enabled: true,
    };
    let text = |t: &str| FieldValue::Text(t.to_owned());
    let multipart = |file: &str| {
        Body::Multipart(vec![
            field("plain", text("@not-a-file;type=x/y"), None),
            field(
                "quoted",
                text("<a \"b\"\\ $(touch CANARY) %PATH%"),
                Some("text/csv"),
            ),
            field(
                "file",
                FieldValue::File(file.to_owned()),
                Some("text/plain"),
            ),
        ])
    };
    let others = [
        ("multipart", multipart("up load;a,b.txt")),
        ("multipart, non-ASCII file name", multipart("tệp.txt")),
        (
            "file body",
            Body::File {
                file: "up load;a,b.txt".to_owned(),
                content_type: None,
            },
        ),
        (
            "file body, non-ASCII name",
            Body::File {
                file: "tệp.txt".to_owned(),
                content_type: None,
            },
        ),
    ];
    for (label, body) in others {
        let request = request("PUT", &base, Vec::new(), body);
        cases.push((label.to_owned(), request, Variables::default()));
    }
    let get = request(
        "GET",
        &format!("{base}/[1-2]{{x}}?a='b'&c=%20"),
        Vec::new(),
        Body::None,
    );
    cases.push(("GET".to_owned(), get, Variables::default()));
    cases
}

#[test]
#[ignore = "starts bash, cmd, PowerShell and curl against 127.0.0.1"]
fn the_real_curl_sends_the_request_from_every_shell() {
    let folder: PathBuf = std::env::temp_dir().join(format!("tt-curl-real-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["up load;a,b.txt", "tệp.txt"] {
        std::fs::write(folder.join(file), "file \"content\"\r\nTiếng Việt\n").unwrap();
    }
    let server = Server::start();
    let mut runs = vec![
        Run::Bash,
        Run::Cmd,
        Run::PowerShell(POWERSHELL, false),
        Run::PowerShell(POWERSHELL, true),
    ];
    if Path::new(PWSH).exists() {
        runs.extend([Run::PowerShell(PWSH, false), Run::PowerShell(PWSH, true)]);
    } else {
        println!("PowerShell 7 is not installed: not checked");
    }
    let mut failed = Vec::new();
    for shell in runs {
        let kind = match shell {
            Run::Bash => Shell::Bash,
            Run::Cmd => Shell::Cmd,
            Run::PowerShell(..) => Shell::PowerShell,
        };
        let (mut sent, mut refused) = (0, 0);
        for (label, request, variables) in cases(server.port) {
            let Ok(written) = curl(&request, &variables, &options(kind, true)) else {
                refused += 1;
                continue;
            };
            // Git's curl opens a file by the ANSI code page: a limit of that curl, not of the
            // command, so it is only noted.
            let unopenable = matches!(shell, Run::Bash) && label.contains("non-ASCII");
            run(shell, &folder, &written.text);
            if unopenable && server.take().is_none() {
                println!("{shell:?} {label}: Git's curl can't open the file");
                continue;
            }
            sent += 1;
            let problem = match server.take() {
                Some(got) => with_input(&request, &variables, |input| {
                    differences(&assemble(input).unwrap(), &got, &folder).join(", ")
                }),
                None => "nothing arrived".to_owned(),
            };
            if !problem.is_empty() {
                failed.push(format!("{shell:?} {label}: {problem}"));
            }
            assert!(!folder.join(CANARY).exists(), "{shell:?} ran {label}");
        }
        println!("{shell:?}: {sent} sent, {refused} refused");
    }
    assert!(failed.is_empty(), "{failed:#?}");
    std::fs::remove_dir_all(&folder).unwrap();
}
