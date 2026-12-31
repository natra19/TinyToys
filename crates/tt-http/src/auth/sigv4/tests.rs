use super::*;

const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The keys of the S3 examples, public placeholders.
const S3: Key<'static> = Key {
    access_key: "AKIAIOSFODNN7EXAMPLE",
    secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    region: "us-east-1",
    service: "s3",
};
const S3_TIME: &str = "20130524T000000Z";
const HOST: &str = "examplebucket.s3.amazonaws.com";

fn s3(method: &str, path: &str, query: &str, extra: &[(&str, &str)], hash: &str) -> String {
    let mut headers = vec![
        ("Host", HOST),
        ("x-amz-content-sha256", hash),
        ("x-amz-date", S3_TIME),
    ];
    headers.extend_from_slice(extra);
    let request = Signable {
        method,
        path,
        query,
        headers: &headers,
        payload_hash: hash,
    };
    signature(S3, S3_TIME, &request)
}

fn signature_of(value: &str) -> &str {
    value.rsplit_once("Signature=").unwrap().1
}

#[test]
fn test_suite_get_vanilla() {
    let key = Key {
        access_key: "AKIDEXAMPLE",
        secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        region: "us-east-1",
        service: "service",
    };
    let request = Signable {
        method: "GET",
        path: "/",
        query: "",
        headers: &[
            ("Host", "example.amazonaws.com"),
            ("X-Amz-Date", "20150830T123600Z"),
        ],
        payload_hash: EMPTY,
    };
    assert_eq!(
        signature(key, "20150830T123600Z", &request),
        "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, \
         SignedHeaders=host;x-amz-date, \
         Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
    );
}

#[test]
fn s3_documented_examples() {
    let get = s3("GET", "/test.txt", "", &[("Range", "bytes=0-9")], EMPTY);
    assert!(get.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,"));
    assert_eq!(
        signature_of(&get),
        "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
    );
    let body = sha256(b"Welcome to Amazon S3.");
    let extra = [
        ("Date", "Fri, 24 May 2013 00:00:00 GMT"),
        ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
    ];
    // `$` as a URL may carry it, and already encoded: both sign the same.
    for path in ["/test$file.text", "/test%24file.text"] {
        assert_eq!(
            signature_of(&s3("PUT", path, "", &extra, &body)),
            "98ad721746da40c64f1a55b78f14c238d841ea1380cd77a1b5971af0ece108bd"
        );
    }
    assert_eq!(
        signature_of(&s3("GET", "/", "lifecycle", &[], EMPTY)),
        "fea454ca298b7da1c68078a5d1bdbfbbe0d65c699e0f91ac7a200a0136783543"
    );
    assert_eq!(
        signature_of(&s3("GET", "/", "prefix=J&max-keys=2", &[], EMPTY)),
        "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"
    );
    assert_eq!(
        signature_of(&s3(
            "GET",
            "/",
            "max-keys=2&prefix=J",
            &[],
            UNSIGNED_PAYLOAD
        )),
        "b1a076428fa68c2c42202ee5a5718b8207f725e451e2157d6b1c393e01fc2e68"
    );
}

#[test]
fn paths_and_queries_are_canonical() {
    let canonical = |service: &str, path: &str, query: &str| {
        let request = Signable {
            method: "GET",
            path,
            query,
            headers: &[("h", "  a   b  "), ("H", "c")],
            payload_hash: "x",
        };
        canonical::request(service, &request).0
    };
    let lines: Vec<String> = canonical("api", "//a%20b/./c/../d$/", "b=%7E+1&a&a=%2F&&")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines[1], "/a%2520b/d%24/");
    assert_eq!(lines[2], "a=&a=%2F&b=~%201");
    assert_eq!(lines[3], "h:a b,c");
    let s3: Vec<String> = canonical("s3", "//a%20b/../%2F%", "")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(s3[1], "//a%20b/../%2F%25");
}

#[test]
fn time_and_streamed_hash() {
    assert_eq!(amz_time(1_369_353_600), "20130524T000000Z");
    let data = vec![7_u8; 200_000];
    assert_eq!(hash_reader(&data[..], &|| false).unwrap(), sha256(&data));
    assert_eq!(hash_reader(&[][..], &|| false).unwrap(), EMPTY);
    let stopped = hash_reader(&data[..], &|| true).unwrap_err();
    assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
}
