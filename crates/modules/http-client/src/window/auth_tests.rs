//! Digest, AWS and client certificates in the window, on the testing backend with a scripted
//! transport.

use std::time::{Duration, SystemTime};

use slint::Model;
use tt_win::cert_store::ClientCertificate;

use crate::jobs::fake::{Answer, Asked};
use crate::module::tests::Setup;

pub(super) const SECRET: &str = "zq9-client-secret";

pub(super) fn asked<T>(setup: &Setup, read: impl FnOnce(&[Asked]) -> T) -> T {
    read(&setup.desktop.script.asked.lock().expect("asked"))
}

pub(super) fn count(setup: &Setup) -> usize {
    asked(setup, <[Asked]>::len)
}

pub(super) fn header(setup: &Setup, at: usize, name: &str) -> Option<String> {
    asked(setup, |all| {
        all[at]
            .headers
            .iter()
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    })
}

pub(super) fn message(setup: &Setup) -> String {
    setup.data(|d| d.get_message()).into()
}

pub(super) fn send(setup: &Setup) {
    setup.act("send", 0);
    setup.answer();
}

pub(super) fn outcome_status(setup: &Setup) -> u16 {
    setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        state.current().outcome().expect("done").status
    })
}

#[test]
fn digest_answers_the_challenge_once_and_shows_both_exchanges() {
    let setup = Setup::opened();
    setup.edit("url", "http://api.test/d");
    setup.act("auth-kind", 6);
    setup.edit("auth-x:user-name", "ada");
    setup.edit("auth-x:password", SECRET);
    let challenge = r#"Digest realm="r", nonce="abc", qop="auth", algorithm=SHA-256"#;
    let refused = Answer::ok(401, &[("WWW-Authenticate", challenge)], "no");
    setup.desktop.script.push(refused.clone());
    setup.desktop.script.push(Answer::ok(200, &[], "in"));
    send(&setup);
    assert_eq!(count(&setup), 2);
    assert_eq!(header(&setup, 0, "Authorization"), None);
    let answer = header(&setup, 1, "Authorization").expect("answered");
    assert!(answer.starts_with("Digest username=\"ada\""), "{answer}");
    assert!(!answer.contains(SECRET));
    assert_eq!(outcome_status(&setup), 200);

    // refused credentials are not tried again and again
    setup.desktop.script.push(refused.clone());
    setup.desktop.script.push(refused);
    send(&setup);
    assert_eq!(count(&setup), 4);
    assert_eq!(outcome_status(&setup), 401);
}

#[test]
fn aws_signs_the_request_and_hashes_a_file_body() {
    let setup = Setup::opened();
    setup.edit("url", "https://bucket.s3.test/o");
    setup.act("auth-kind", 7);
    setup.edit("auth-x:access-key", "AKIDEXAMPLE");
    setup.edit("auth-x:secret-key", SECRET);
    setup.edit("auth-x:service", "s3");
    setup.act("send", 0);
    assert_eq!(message(&setup), "No value for the AWS region.");
    assert!(setup.desktop.requests.borrow().is_empty());

    setup.edit("auth-x:region", "eu-west-1");
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("o.bin");
    std::fs::write(&path, b"abc").expect("a file");
    setup.act("body-kind", 6);
    setup.act("file-choose", 0);
    let token = *setup.desktop.picks.borrow().last().expect("a dialog");
    setup.reply(super::desktop::Reply::Picked {
        token,
        path: Some(path),
    });
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    send(&setup);
    assert_eq!(
        header(&setup, 0, "x-amz-content-sha256").as_deref(),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    let signed = header(&setup, 0, "Authorization").expect("signed");
    assert!(
        signed.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"),
        "{signed}"
    );
    assert!(!signed.contains(SECRET));
    asked(&setup, |all| assert_eq!(all[0].body, b"abc"));
}

#[test]
fn a_client_certificate_is_chosen_per_origin_and_only_offered_there() {
    let setup = Setup::opened();
    let certificate = |subject: &str, thumbprint: &str, has_private_key| ClientCertificate {
        thumbprint: thumbprint.to_owned(),
        subject: subject.to_owned(),
        issuer: "Test CA".to_owned(),
        not_after: SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000),
        has_private_key,
    };
    setup.edit("url", "https://mtls.test/x");
    setup.act("auth-kind", 8);
    setup.act("send", 0);
    assert_eq!(message(&setup), "Choose a client certificate first.");

    setup.act("choose-certificate", 0);
    assert!(message(&setup).starts_with("No certificates with a private key."));

    *setup.desktop.certificates.borrow_mut() = vec![
        certificate("Public only", "aa", false),
        certificate("Ada", "bb", true),
    ];
    setup.act("choose-certificate", 0);
    assert_eq!(setup.data(|d| d.get_f_choices().row_count()), 1);
    setup.act("form-ok", 0);
    assert!(setup.data(|d| d.get_certificate()).starts_with("Ada"));

    let moved = Answer::ok(302, &[("Location", "https://other.test/y")], "");
    setup.desktop.script.push(moved);
    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    send(&setup);
    asked(&setup, |all| {
        assert_eq!(all[0].client_certificate.as_deref(), Some("bb"));
        assert_eq!(all[1].client_certificate, None, "another origin");
    });
}

#[test]
fn digest_says_what_it_cannot_answer() {
    let setup = Setup::opened();
    setup.edit("url", "http://api.test/d");
    setup.act("auth-kind", 6);
    setup.edit("auth-x:user-name", "ada");
    setup.edit("auth-x:password", SECRET);
    let challenge = r#"Digest realm="r", nonce="abc", qop="auth-int""#;
    let headers = [("WWW-Authenticate", challenge)];
    setup.desktop.script.push(Answer::ok(401, &headers, "no"));
    send(&setup);
    assert_eq!(count(&setup), 1);
    assert_eq!(
        setup.data(|d| d.get_res_notes()),
        "The server asks for a kind of Digest TinyToys can't do."
    );
}
