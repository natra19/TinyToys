use super::*;

const NONCE: &str = "7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v";
const CNONCE: &str = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
const OPAQUE: &str = "FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS";
const USER: Credentials<'static> = Credentials {
    user_name: "Mufasa",
    password: "Circle of Life",
};

fn offer(algorithm: &str, extra: &str) -> String {
    format!(
        "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", \
         algorithm={algorithm}, nonce=\"{NONCE}\", opaque=\"{OPAQUE}\"{extra}"
    )
}

fn answer(digest: &mut Digest, challenges: &[&str]) -> Result<Option<String>, DigestError> {
    digest.answer(challenges, "GET", "/dir/index.html", USER, CNONCE)
}

fn first(challenge: &str) -> String {
    answer(&mut Digest::new(), &[challenge]).unwrap().unwrap()
}

#[test]
fn rfc_7616_md5_and_sha256_examples() {
    let md5 = first(&offer("MD5", ""));
    assert!(md5.contains("response=\"8ca523f5e9506fed4657c9700eebdbec\""));
    assert!(md5.starts_with("Digest username=\"Mufasa\", realm=\"http-auth@example.org\""));
    assert!(md5.contains("algorithm=MD5,"));
    assert!(md5.contains("nc=00000001,"));
    assert!(md5.contains("qop=auth,"));
    assert!(md5.contains(&format!("opaque=\"{OPAQUE}\"")));
    let sha = first(&offer("SHA-256", ""));
    assert!(
        sha.contains(
            "response=\"753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1\""
        )
    );
}

#[test]
fn first_supported_challenge_in_the_server_order() {
    let unknown = offer("SHA-512-256", "");
    let sha = offer("SHA-256", "");
    let md5 = offer("MD5", "");
    let both = format!("{unknown}, {sha}, {md5}");
    assert!(first(&both).contains("algorithm=SHA-256,"));
    let split = answer(&mut Digest::new(), &["Basic realm=\"x\"", &md5, &sha]);
    assert!(split.unwrap().unwrap().contains("algorithm=MD5,"));
    let mixed = format!("Negotiate a87421000492aa874209af8bc028==, Bearer, {sha}");
    assert!(first(&mixed).contains("algorithm=SHA-256,"));
}

#[test]
fn what_cannot_be_done_is_said() {
    for challenge in [
        "Digest realm=\"r\", nonce=\"n\"",
        "Digest realm=\"r\", nonce=\"n\", qop=\"auth-int\"",
        "Digest realm=\"r\", nonce=\"n\", qop=auth, algorithm=SHA-512-256",
        "Digest nonce=\"n\", qop=auth",
        "Digest realm=\"r\", qop=auth",
        "Digest realm=\"r\", nonce=\"a\", nonce=\"b\", qop=auth, x",
    ] {
        let result = answer(&mut Digest::new(), &[challenge]);
        // A repeated parameter drops the whole challenge, so nothing Digest is left.
        assert!(!matches!(result, Ok(Some(_))), "{challenge}");
    }
    assert_eq!(
        answer(&mut Digest::new(), &["Digest realm=\"r\", nonce=\"n\""]),
        Err(DigestError::Unsupported)
    );
    assert_eq!(answer(&mut Digest::new(), &["Basic realm=\"r\""]), Ok(None));
}

#[test]
fn hostile_challenges_do_not_panic() {
    let huge = format!("Digest realm=\"{}\"", "a".repeat(100_000));
    let many = "Digest a=1, ".repeat(2_000);
    let long = offer("MD5", "");
    let mut cases = vec![
        String::new(),
        ",,,, ,".into(),
        "Digest".into(),
        "Digest =".into(),
        "Digest realm=\"".into(),
        "Digest realm=\"\\".into(),
        "=\"\"".into(),
        "Digest realm=é nonce=ü, qop=auth".into(),
        "€€€ Digest".into(),
        huge,
        many,
    ];
    cases.extend((0..long.len()).filter_map(|at| long.get(..at).map(str::to_owned)));
    for case in cases {
        let _ = answer(&mut Digest::new(), &[&case]);
    }
}

#[test]
fn wrong_password_ends_after_one_try() {
    let mut digest = Digest::new();
    let challenge = offer("SHA-256", "");
    assert!(answer(&mut digest, &[&challenge]).unwrap().is_some());
    assert_eq!(answer(&mut digest, &[&challenge]), Ok(None));
}

#[test]
fn stale_is_retried_once_and_never_weaker() {
    let mut digest = Digest::new();
    assert!(
        answer(&mut digest, &[&offer("SHA-256", "")])
            .unwrap()
            .is_some()
    );
    let weaker = offer("MD5", ", stale=true");
    assert_eq!(answer(&mut digest, &[&weaker]), Ok(None));
    let stale = offer("SHA-256", ", stale=TRUE");
    let second = answer(&mut digest, &[&stale]).unwrap().unwrap();
    assert!(second.contains("nc=00000002,"), "same nonce counts on");
    assert_eq!(answer(&mut digest, &[&stale]), Ok(None));

    let mut digest = Digest::new();
    assert!(answer(&mut digest, &[&offer("MD5", "")]).unwrap().is_some());
    let fresh = offer("MD5", ", stale=true").replace(NONCE, "another");
    let second = answer(&mut digest, &[&fresh]).unwrap().unwrap();
    assert!(second.contains("nc=00000001,"), "a new nonce counts anew");
}

#[test]
fn session_form_userhash_quoting_and_non_ascii() {
    let session = first(&offer("MD5-sess", ""));
    assert!(session.contains("algorithm=MD5-sess,"));
    assert!(!session.contains("8ca523f5e9506fed4657c9700eebdbec"));

    let hashed = first(&offer("SHA-256", ", userhash=true"));
    assert!(hashed.contains("userhash=true"));
    assert!(!hashed.contains("Mufasa"));

    let quoted = first("Digest realm=\"a\\\"b\\\\c\", nonce=\"n\", qop=auth");
    assert!(quoted.contains("realm=\"a\\\"b\\\\c\""));

    let user = Credentials {
        user_name: "Ja\u{308}s\u{f8}n Doe",
        password: "Secret, or not?",
    };
    let challenge = "Digest realm=\"r\", nonce=\"n\", qop=auth, charset=UTF-8";
    let header = Digest::new()
        .answer(&[challenge], "GET", "/", user, CNONCE)
        .unwrap()
        .unwrap();
    // Normalization Form C: the combining mark is gone.
    assert!(header.starts_with("Digest username*=UTF-8''J%C3%A4s%C3%B8n%20Doe,"));
    assert!(!header.contains("username=\""));
}

#[test]
fn a_new_request_after_a_redirect_is_answered_again() {
    let challenge = offer("SHA-256", "");
    // 401, 301, 401
    let mut digest = Digest::new();
    let to = |digest: &mut Digest, method: &str, uri: &str, challenge: &str| {
        digest
            .answer(&[challenge], method, uri, USER, CNONCE)
            .unwrap()
    };
    assert!(to(&mut digest, "GET", "/dir", &challenge).is_some());
    let second = to(&mut digest, "GET", "/dir/", &challenge).expect("another path");
    assert!(second.contains("nc=00000002,"), "the nonce counts on");
    assert_eq!(to(&mut digest, "GET", "/dir/", &challenge), None, "refused");

    // 401, 303, 401
    let mut digest = Digest::new();
    assert!(to(&mut digest, "POST", "/form", &challenge).is_some());
    assert!(to(&mut digest, "GET", "/form", &challenge).is_some());

    // the stale retry is one per request
    let stale = offer("SHA-256", ", stale=true");
    assert!(to(&mut digest, "GET", "/form", &stale).is_some());
    assert_eq!(to(&mut digest, "GET", "/form", &stale), None);
    assert!(to(&mut digest, "GET", "/done", &challenge).is_some());
    assert!(to(&mut digest, "GET", "/done", &stale).is_some());
}
