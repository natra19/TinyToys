//! Which files in `capture-temp` this feature made, so that the clean-up touches no others.

/// Start and end of the name a picture has while it is being written.
pub const PARTIAL_PREFIX: &str = ".tinytoys-capture-";
pub const PARTIAL_SUFFIX: &str = ".tmp";
/// Start and end of the name the pictures of a GIF recording have until it is encoded.
pub const GIF_PREFIX: &str = ".tinytoys-gif-";
pub const GIF_SUFFIX: &str = ".frames";
/// Start and end of the name of the copy the trim window decodes from.
pub const PREVIEW_PREFIX: &str = ".tinytoys-preview-";
pub const PREVIEW_SUFFIX: &str = ".mp4";

/// Whether `name` is a half-written picture, the pictures of a GIF recording, the copy the
/// trim window decodes, or `Screenshot 2026-12-29 14-20-05.png`, with or
/// without ` (2)`, as [`super::names`] makes them.
pub fn is_temp_file(name: &str) -> bool {
    if name.starts_with(PARTIAL_PREFIX) {
        return name.ends_with(PARTIAL_SUFFIX);
    }
    if name.starts_with(GIF_PREFIX) {
        return name.ends_with(GIF_SUFFIX);
    }
    if name.starts_with(PREVIEW_PREFIX) {
        return name.ends_with(PREVIEW_SUFFIX);
    }
    name.strip_prefix("Screenshot ")
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(is_stamp_and_number)
}

/// `0000-00-00 00-00-00`, then nothing or ` (n)`.
fn is_stamp_and_number(text: &str) -> bool {
    const SHAPE: &[u8] = b"0000-00-00 00-00-00";
    let Some((stamp, rest)) = text.split_at_checked(SHAPE.len()) else {
        return false;
    };
    let shaped = stamp.bytes().zip(SHAPE).all(|(found, &expected)| {
        if expected == b'0' {
            found.is_ascii_digit()
        } else {
            found == expected
        }
    });
    let numbered = rest.is_empty()
        || rest
            .strip_prefix(" (")
            .and_then(|r| r.strip_suffix(')'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    shaped && numbered
}

#[cfg(test)]
mod tests;
