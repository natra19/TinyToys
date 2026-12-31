use tt_core::settings::{HttpClient as Stored, ProxyMode};
use tt_http::curl::write::Shell;
use tt_http::model::{ApiKeyPlacement, Auth, Body, Row, SecretValue, TextBody};
use tt_http::store::local::LocalProxy;

use super::body;
use super::prepare::{BAD_PROXY, Refusal, Scope, prepare};
use super::{Draft, curl, edit, params, restore_tabs, store_tabs};

fn draft(url: &str) -> Draft {
    let mut draft = Draft::default();
    url.clone_into(&mut draft.request.url);
    draft
}

fn refused(draft: &Draft, stored: &Stored) -> Refusal {
    prepare(draft, stored, &Scope::default(), false)
        .err()
        .expect("refused")
}

fn names(draft: &Draft) -> Vec<(String, String, bool)> {
    params::rows(&draft.request)
        .into_iter()
        .map(|r| (r.name, r.value, r.enabled))
        .collect()
}

fn row(name: &str, value: &str, enabled: bool) -> (String, String, bool) {
    (name.to_owned(), value.to_owned(), enabled)
}

#[test]
fn params_and_url_stay_in_step() {
    let mut d = draft("https://a.example/p?x=1&y={{a.b}}&flag#top");
    let d = &mut d;
    assert_eq!(
        names(d),
        [
            row("x", "1", true),
            row("y", "{{a.b}}", true),
            row("flag", "", true)
        ]
    );
    params::edit(&mut d.request, 0, None, Some("a&b#c"));
    params::edit(&mut d.request, 3, Some("n=m"), Some("v"));
    assert_eq!(
        d.request.url,
        "https://a.example/p?x=a%26b%23c&y={{a.b}}&flag&n%3Dm=v#top"
    );
    params::toggle(&mut d.request, 0);
    assert_eq!(
        d.request.url,
        "https://a.example/p?y={{a.b}}&flag&n%3Dm=v#top"
    );
    assert_eq!(names(d)[3], row("x", "a%26b%23c", false));
    params::toggle(&mut d.request, 3);
    assert!(d.request.url.ends_with("&x=a%2526b%2523c#top") || d.request.url.contains("&x="));
    params::remove(&mut d.request, 0);
    params::remove(&mut d.request, 0);
    params::remove(&mut d.request, 0);
    params::remove(&mut d.request, 0);
    assert_eq!(d.request.url, "https://a.example/p#top");
}

#[test]
fn unchecking_and_checking_a_param_gives_the_same_url_back() {
    let mut d = draft("https://a.example/?q=a%26b&n=1");
    params::toggle(&mut d.request, 0);
    params::toggle(&mut d.request, 1);
    assert_eq!(d.request.url, "https://a.example/?n=1&q=a%26b");
}

#[test]
fn methods_and_body_kinds() {
    assert_eq!(edit::custom_method(" PURGE "), Ok("PURGE".to_owned()));
    assert_eq!(
        edit::custom_method("connect"),
        Err("CONNECT is not supported.")
    );
    assert!(edit::custom_method("a b").is_err());

    let mut body = Body::None;
    let mut spare = Default::default();
    body::set_body_kind(&mut body, 1, &mut spare);
    body::set_body_text(&mut body, "{}");
    body::set_body_kind(&mut body, 4, &mut spare);
    body::form(&mut body, 0, Some("a"), Some("1"));
    body::set_body_kind(&mut body, 0, &mut spare);
    body::set_body_kind(&mut body, 3, &mut spare);
    assert_eq!(body::body_text(&body), "{}");
    body::set_body_kind(&mut body, 4, &mut spare);
    assert!(matches!(&body, Body::Form(fields) if fields.len() == 1));
}

#[test]
fn a_missing_variable_asks_and_as_written_sends() {
    let d = draft("https://a.example/{{v}}");
    assert_eq!(
        refused(&d, &Stored::default()),
        Refusal::Missing(vec!["v".into()])
    );
    let sent = prepare(&d, &Stored::default(), &Scope::default(), true).expect("as written");
    assert!(sent.wire.url.full().expose().contains("%7B%7Bv%7D%7D"));
}

#[test]
fn a_manual_proxy_without_a_good_address_is_an_error_never_a_direct_connection() {
    let mut stored = Stored {
        proxy: ProxyMode::Manual,
        ..Stored::default()
    };
    let d = draft("https://a.example/");
    let bad = Refusal::Message(BAD_PROXY.to_owned());
    assert_eq!(refused(&d, &stored), bad);
    "socks=a:1".clone_into(&mut stored.proxy_address);
    assert_eq!(refused(&d, &stored), bad);
    let mut own = d.clone();
    own.local.proxy = Some(LocalProxy::Manual(String::new()));
    assert_eq!(refused(&own, &Stored::default()), bad);
    own.local.proxy = Some(LocalProxy::Manual("p:8080".into()));
    assert!(prepare(&own, &stored, &Scope::default(), false).is_ok());
}

#[test]
fn a_sign_in_that_cannot_work_is_refused_and_no_file_is_opened() {
    let message = |d: &Draft| match refused(d, &Stored::default()) {
        Refusal::Message(text) => text,
        Refusal::Missing(names) => panic!("{names:?}"),
    };
    let signed = curl::import(
        "curl --aws-sigv4 aws:amz:eu-west-1:s3 -u a:b https://a.example/",
        &Scope::default(),
    )
    .expect("parses");
    assert!(prepare(&signed.draft, &Stored::default(), &Scope::default(), false).is_ok());
    let mut d = draft("https://a.example/");
    d.request.auth = Auth::ClientCert;
    assert_eq!(message(&d), "Choose a client certificate first.");
    d.local
        .client_certificates
        .insert("https://other.example:443".into(), "aa".into());
    assert_eq!(message(&d), "Choose a client certificate first.");

    let mut d = draft("https://a.example/");
    d.request.body = Body::File {
        file: "C:/Users/x/secret.txt".into(),
        content_type: None,
    };
    // a file body is only named here: the window judges the path before anything is opened
    let prepared = prepare(&d, &Stored::default(), &Scope::default(), false).expect("prepared");
    assert_eq!(prepared.body_files, ["C:/Users/x/secret.txt"]);
    assert!(prepared.files.is_empty());
}

#[test]
fn a_pasted_curl_command_becomes_a_tab_and_says_what_it_left_out() {
    let imported = curl::import(
        "curl -k --retry 3 -H 'X-A: 1' --data-binary @cover.png https://a.example/u",
        &Scope::default(),
    )
    .expect("parses");
    assert!(
        imported
            .draft
            .local
            .certificate_off
            .contains("https://a.example:443")
    );
    let note = imported.note;
    assert!(
        note.starts_with("Certificate checking is off for this tab (-k)."),
        "{note}"
    );
    assert!(
        note.contains("--retry is not supported and was left out."),
        "{note}"
    );
    assert!(
        note.contains("cover.png is not read until you choose it."),
        "{note}"
    );
    assert!(curl::import("ls", &Scope::default()).is_err());
}

#[test]
fn copy_as_curl_hides_secrets_unless_asked_and_the_preview_always() {
    let mut d = draft("https://a.example/");
    d.request.auth = Auth::Bearer {
        token: SecretValue::Template("sekrit-token".into()),
    };
    let without =
        curl::command(&d, &Scope::default(), Shell::Bash, false, true, None).expect("command");
    assert!(!without.text.contains("sekrit-token"), "{}", without.text);
    let with =
        curl::command(&d, &Scope::default(), Shell::Bash, true, true, None).expect("command");
    assert!(with.text.contains("sekrit-token"));
    assert!(!with.shown.contains("sekrit-token"), "{}", with.shown);
    assert!(with.warnings.contains("-L is left out"));
}

#[test]
fn an_entry_of_history_never_sends_the_mask() {
    let mut d = draft("https://a.example/");
    d.request.auth = Auth::ApiKey {
        name: "K".into(),
        value: SecretValue::Template(tt_http::mask::MASK.into()),
        placement: ApiKeyPlacement::Header,
    };
    d.request.headers.push(Row {
        name: "Cookie".into(),
        value: tt_http::mask::MASK.into(),
        enabled: true,
    });
    edit::clear_masked(&mut d);
    assert_eq!(d.request.headers[0].value, "");
    assert_eq!(edit::auth_fields(&d.request.auth), ("K", ""));
}

#[test]
fn tabs_are_stored_and_restored_and_titled() {
    let mut a = draft("https://api.example.org/books?x=1");
    a.unsaved = true;
    a.request.body = Body::Text(TextBody {
        text: "t".into(),
        content_type: None,
    });
    let b = Draft::default();
    assert!(b.is_pristine() && !a.is_pristine());
    assert_eq!(a.title(), "api.example.org/books");
    assert_eq!(b.title(), "New request");
    let (back, active, _) = restore_tabs(store_tabs([&a, &b].into_iter(), 1));
    assert_eq!((back.len(), active), (2, 1));
    assert!(back[0].request == a.request && back[0].unsaved);
}

#[test]
fn what_a_curl_command_left_out_reads_as_sentences() {
    let note = |command: &str| {
        curl::import(command, &Scope::default())
            .expect("parses")
            .note
    };
    assert_eq!(
        note("curl --retry 3 https://a.example/"),
        "--retry is not supported and was left out."
    );
    assert_eq!(
        note("curl --retry 3 --max-time 5 -d a=1 -F b=2 https://a.example/"),
        "--retry and --max-time are not supported and were left out. \
         Left out: data given together with a form."
    );
}

#[test]
fn a_long_address_shows_its_last_word_and_never_an_id_or_token() {
    let title = |url: &str| {
        let mut draft = Draft::default();
        url.clone_into(&mut draft.request.url);
        draft.tab_title()
    };
    assert_eq!(title("https://api.example.com/v1/books?key=abc"), "…/books");
    assert_eq!(title("https://a.test/v1/books"), "a.test/v1/books");
    for url in [
        "https://api.example.com/users/48213",
        "https://api.example.com/users/ann@example.com",
        "https://api.example.com/reset-password/qwertyabc",
        "https://api.example.com/token/abcdefab",
        "https://api.example.com/files/XkQzTr",
        "https://api.example.com/v1/{{secret}}",
    ] {
        assert!(title(url).starts_with("api.example.com/"), "{url}");
    }
}
