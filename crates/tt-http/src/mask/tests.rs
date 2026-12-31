use super::*;
use crate::model::{
    ApiKeyPlacement, Auth, Body, BodyField, FORMAT, FieldValue, Request, RequestSettings, Row,
    SecretValue, TextBody,
};

#[test]
fn marked_text_keeps_its_secret_parts_apart() {
    let mut text = Marked::plain("a=");
    text.push(&Marked::secret("one"));
    text.push(&Marked::secret("two"));
    text.push_str("&é=");
    text.push(&Marked::secret("x"));
    assert_eq!(text.masked(), "a=••••••••&é=••••••••");
    assert_eq!(text.slice(3..7).masked(), "••••••••");
    assert_eq!(format!("{text:?}"), format!("{:?}", text.masked()));
}

#[test]
fn scrub_covers_overlapping_secrets() {
    let mut secrets = Secrets::default();
    secrets.add("abab");
    secrets.add("bc");
    secrets.add("");
    assert_eq!(secrets.scrub("xabababc y"), "x•••••••• y");
    assert_eq!(secrets.scrub("nothing"), "nothing");
    assert_eq!(format!("{secrets:?}"), "Secrets(..)");
}

fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.into(),
        value: value.into(),
        enabled: true,
    }
}

fn request(url: &str, auth: Auth, body: Body) -> Request {
    Request {
        format: FORMAT,
        name: "r".into(),
        method: "GET".into(),
        url: url.into(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: vec![row("password", "typed-param")],
        headers: vec![
            row("authorization", "Bearer typed-auth"),
            row("Cookie", "typed-cookie"),
            row("X-Api-Key", "typed-key"),
            row("Api-Key", "{{k}}"),
            row("Proxy-Authorization", "Basic {{p}}"),
            row("X-Custom", "typed-custom"),
            row("Accept", "a/b"),
        ],
        auth,
        body,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

#[test]
fn history_keeps_names_and_hides_typed_secrets() {
    let auth = Auth::ApiKey {
        name: "X-Custom".into(),
        value: SecretValue::Template("typed-value".into()),
        placement: ApiKeyPlacement::Header,
    };
    let field = |name: &str, value: &str| BodyField {
        name: name.into(),
        value: FieldValue::Text(value.into()),
        content_type: None,
        enabled: false,
    };
    let body = Body::Form(vec![
        field("client_secret", "typed-field"),
        field("Signature", "{{sig}}"),
        field("q", "kept"),
    ]);
    let url = "https://u:typed-pass@h/p?access_token=typed-token&api%5Fkey=typed-enc&key={{k}}&q=1#access_token=typed-frag";
    let kept = for_history(&request(url, auth, body), None);
    let text = format!("{kept:?}");
    assert!(!text.contains("typed-"), "{text}");
    assert_eq!(
        kept.url,
        "https://••••••••@h/p?access_token=••••••••&api%5Fkey=••••••••&key={{k}}&q=1"
    );
    let values: Vec<&str> = kept.headers.iter().map(|r| r.value.as_str()).collect();
    assert_eq!(
        values,
        [MASK, MASK, MASK, "{{k}}", "Basic {{p}}", MASK, "a/b"]
    );
    assert!(matches!(&kept.body, Body::Form(f)
        if f[1].value == FieldValue::Text("{{sig}}".into())
            && f[2].value == FieldValue::Text("kept".into())));
}

#[test]
fn history_hides_every_typed_auth_secret_and_keeps_references() {
    let typed = || SecretValue::Template("typed-secret".into());
    let auths = [
        Auth::Basic {
            user_name: "u".into(),
            password: typed(),
        },
        Auth::Bearer { token: typed() },
        Auth::Digest {
            user_name: "u".into(),
            password: typed(),
        },
        Auth::OAuth2(crate::model::OAuth2 {
            client_secret: typed(),
            ..Default::default()
        }),
        Auth::Aws {
            access_key: typed(),
            secret_key: typed(),
            session_token: typed(),
            region: "r".into(),
            service: "s".into(),
        },
    ];
    for auth in auths {
        let mut request = request("h", auth, Body::None);
        request.headers.clear();
        request.params.clear();
        let kept = for_history(&request, None);
        let (Auth::Basic {
            password: secret, ..
        }
        | Auth::Digest {
            password: secret, ..
        }
        | Auth::Bearer { token: secret }
        | Auth::Aws {
            secret_key: secret, ..
        }
        | Auth::OAuth2(crate::model::OAuth2 {
            client_secret: secret,
            ..
        })) = kept.auth
        else {
            panic!("auth kept");
        };
        assert!(secret == SecretValue::Template(MASK.into()));
    }
    let reference = Auth::Bearer {
        token: SecretValue::Template("{{t}}".into()),
    };
    let kept = for_history(&request("h", reference.clone(), Body::None), None);
    assert_eq!(kept.auth, reference);
}

#[test]
fn history_hides_an_inherited_api_key_and_drops_large_bodies() {
    let body = Body::Json(TextBody {
        text: "x".repeat(64 * 1024 + 1),
        content_type: None,
    });
    let request = request("h?mine=typed-q", Auth::Inherit, body);
    let kept = for_history(&request, Some(("mine", ApiKeyPlacement::Query)));
    assert_eq!(kept.url, "h?mine=••••••••");
    assert!(matches!(kept.body, Body::Json(b) if b.text.is_empty()));
}
