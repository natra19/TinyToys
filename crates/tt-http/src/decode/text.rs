//! The charset of a response body and of header values.

use encoding_rs::{Encoding, UTF_8};

/// A body as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Text {
        text: String,
        /// `Shown as UTF-8; some characters could not be read.`
        unreadable: bool,
    },
    /// A NUL byte and no charset: not text.
    Binary,
}

/// BOM first, then the `charset` of `content_type`, then UTF-8.
pub fn text(bytes: &[u8], content_type: Option<&str>) -> Text {
    let bom = Encoding::for_bom(bytes);
    let declared = content_type
        .and_then(charset)
        .and_then(|label| Encoding::for_label(label.as_bytes()));
    if bom.is_none() && declared.is_none() && bytes.contains(&0) {
        return Text::Binary;
    }
    let (encoding, skip) = bom.unwrap_or((declared.unwrap_or(UTF_8), 0));
    let bytes = &bytes[skip..];
    let (decoded, errors) = encoding.decode_without_bom_handling(bytes);
    let text = if errors {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        decoded.into_owned()
    };
    Text::Text {
        text,
        unreadable: errors,
    }
}

/// The `charset` parameter of a media type.
fn charset(content_type: &str) -> Option<&str> {
    content_type.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| value.trim().trim_matches('"'))
    })
}

/// A header value: UTF-8 when it is valid, else Latin-1.
pub fn header_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}
