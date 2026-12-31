//! The one thing loopback cannot show without changing the certificate store: a checked
//! certificate that passes. Ignored; run by hand, it asks public test sites.

use std::time::Duration;

use super::*;

fn get(host: &str) -> Result<Response, HttpError> {
    let mut request = Request::new(true, host, 443);
    request.headers = vec![("User-Agent".to_owned(), "TinyToys-test".to_owned())];
    request.timeout = Duration::from_secs(20);
    send(&Session::new().expect("session"), &request)
}

#[test]
#[ignore = "uses the internet"]
fn checked_certificates_against_public_test_sites() {
    let good = get("example.com").expect("a good certificate passes");
    println!("example.com: {}", good.head().status);
    assert_eq!(good.head().status, 200);
    let mut wrong = Vec::new();
    for host in [
        "expired.badssl.com",
        "self-signed.badssl.com",
        "wrong.host.badssl.com",
        "revoked.badssl.com",
    ] {
        let outcome = get(host).map(|response| response.head().status);
        println!("{host}: {outcome:?}");
        let as_expected = match outcome.map_err(|error| error.kind) {
            Err(HttpErrorKind::Certificate { problems, .. }) => match host {
                "expired.badssl.com" => problems.expired(),
                "self-signed.badssl.com" => problems.untrusted(),
                "wrong.host.badssl.com" => problems.wrong_host(),
                _ => problems.revoked(),
            },
            _ => false,
        };
        if !as_expected {
            wrong.push(host);
        }
    }
    assert!(wrong.is_empty(), "not refused as expected: {wrong:?}");
}
