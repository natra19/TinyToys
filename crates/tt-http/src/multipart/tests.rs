use std::io::{self, Read};

use super::*;

fn text(name: &str, value: &str) -> Part {
    Part {
        name: Marked::plain(name),
        value: PartValue::Text(Marked::plain(value)),
        content_type: None,
    }
}

fn file(name: &str, path: &str) -> Part {
    Part {
        name: Marked::plain(name),
        value: PartValue::File(Marked::plain(path)),
        content_type: None,
    }
}

fn read_all(layout: Layout, files: Vec<&[u8]>, step: usize) -> io::Result<Vec<u8>> {
    let mut reader = layout.reader(files);
    let mut out = Vec::new();
    let mut buffer = vec![0; step];
    loop {
        match reader.read(&mut buffer)? {
            0 => return Ok(out),
            read => out.extend_from_slice(&buffer[..read]),
        }
    }
}

#[test]
fn bytes_and_length_are_exact_at_every_buffer_size() {
    let mut typed = text("j\"\r\nson", "{}\n");
    typed.content_type = Some(Marked::plain("application/json"));
    let parts = [
        text("a", "ti\u{1ebf}ng"),
        typed,
        file("f", "dir\\sub/\u{1ea3}nh \"1\".PNG"),
        file("e", "empty.bin"),
    ];
    let layout = layout(&parts, "XyZ", &[3, 0]).unwrap();
    let expected = "--XyZ\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nti\u{1ebf}ng\r\n\
        --XyZ\r\nContent-Disposition: form-data; name=\"j%22%0D%0Ason\"\r\n\
        Content-Type: application/json\r\n\r\n{}\n\r\n\
        --XyZ\r\nContent-Disposition: form-data; name=\"f\"; filename=\"\u{1ea3}nh %221%22.PNG\"\r\n\
        Content-Type: image/png\r\n\r\nabc\r\n\
        --XyZ\r\nContent-Disposition: form-data; name=\"e\"; filename=\"empty.bin\"\r\n\
        Content-Type: application/octet-stream\r\n\r\n\r\n--XyZ--\r\n";
    assert_eq!(layout.length, expected.len() as u64);
    for step in [1, 2, 7, 4096] {
        let files: Vec<&[u8]> = vec![b"abc", b""];
        let body = read_all(layout.clone(), files, step).unwrap();
        assert_eq!(body, expected.as_bytes(), "step {step}");
    }
}

#[test]
fn a_shorter_file_is_an_error_and_a_longer_one_is_cut() {
    let parts = [file("f", "a")];
    let made = layout(&parts, "b", &[3]).unwrap();
    let error = read_all(made.clone(), vec![b"ab"], 64).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    let body = read_all(made.clone(), vec![b"abcdef"], 64).unwrap();
    assert_eq!(body.len() as u64, made.length);
}

#[test]
fn refusals() {
    let parts = [file("f", "a")];
    assert_eq!(layout(&parts, "b", &[]), Err(MultipartError::FileCount));
    assert_eq!(
        layout(&parts, "b", &[MAX_BODY]),
        Err(MultipartError::TooLarge)
    );
    assert_eq!(
        layout(&parts, "b", &[u64::MAX]),
        Err(MultipartError::TooLarge)
    );
    for bad in ["", "a ", "a\r\nb", "a\"b", &"a".repeat(71)] {
        assert_eq!(layout(&[], bad, &[]), Err(MultipartError::Boundary));
    }
    assert_eq!(
        layout(&[text("a", "x--bnd")], "bnd", &[]),
        Err(MultipartError::BoundaryInValue)
    );
    let mut typed = text("a", "x");
    typed.content_type = Some(Marked::plain("a/b\r\nX: 1"));
    assert_eq!(layout(&[typed], "b", &[]), Err(MultipartError::ContentType));
}

#[test]
fn secrets_stay_masked_in_the_preview_and_go_out_in_the_bytes() {
    let mut part = text("token", "");
    let mut value = Marked::plain("v=");
    value.push(&Marked::secret("s3cr3t"));
    part.value = PartValue::Text(value);
    let parts = [part, file("f", "x/y.txt")];
    let (shown, cut) = preview(&parts, "b", &[12]).unwrap();
    assert!(!shown.contains("s3cr3t") && shown.contains("v=••••••••"));
    assert!(shown.contains("<y.txt, 12 bytes>") && !cut);
    let made = layout(&parts, "b", &[0]).unwrap();
    let body = read_all(made, vec![b""], 64).unwrap();
    assert!(String::from_utf8(body).unwrap().contains("v=s3cr3t"));
    let huge = [text("a", &"\u{1ebf}".repeat(MAX_PREVIEW))];
    let (shown, cut) = preview(&huge, "b", &[]).unwrap();
    assert!(cut && shown.len() <= MAX_PREVIEW);
}

#[test]
fn boundaries() {
    let made = boundary([255; 16]);
    assert!(is_boundary(&made) && made.len() == 38);
    assert_eq!(
        parameter("multipart/form-data; charset=x; Boundary=\"a b\""),
        Some("a b".to_owned())
    );
    assert_eq!(parameter("multipart/form-data"), None);
}
